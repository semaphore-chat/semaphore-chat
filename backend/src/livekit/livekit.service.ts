import { Injectable, Inject, Logger, HttpStatus } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import {
  AccessToken,
  RoomServiceClient,
  TrackSource,
} from 'livekit-server-sdk';
import { CreateTokenDto } from './dto/create-token.dto';
import { TokenResponseDto } from './dto/token-response.dto';
import { LivekitException } from './exceptions/livekit.exception';
import { ROOM_SERVICE_CLIENT } from './providers/room-service.provider';
import { FULL_PUBLISH_GRANT, PublishGrant } from './publish-grant.util';
import { withTimeout } from './livekit-request-timeout.util';
import {
  LIVEKIT_ISSUED_AT_ATTRIBUTE,
  LIVEKIT_REPLAY_NOTICE_ATTRIBUTE,
  LIVEKIT_SESSION_ATTRIBUTE,
  LIVEKIT_SOUND_EVENTS_ATTRIBUTE,
  signIssuedAt,
  signSessionId,
} from './livekit-token-attributes.util';
import {
  hasRecorderIdentity,
  isReplayRecorderParticipant,
} from './replay-recorder.util';

/** A LiveKit room a participant is in, with its attributes there. */
export interface LivekitParticipantRoom {
  roomName: string;
  attributes: Record<string, string>;
}

/** One participant's connection to a LiveKit room. */
export interface LivekitSession {
  sid: string;
  /** When it began, in ms since the epoch, by LiveKit's clock. */
  joinedAt: number;
  /** Their app shows the notice of a replay that keeps voices. */
  replayNotice?: true;
}

/** A soundboard press waits this long for LiveKit, then goes without it. */
export const SOUNDBOARD_AUDIENCE_TIMEOUT_MS = 1000;

/**
 * LiveKit participant kinds that don't listen: ingress (1) and egress (2).
 * The server SDK doesn't export the enum.
 */
const NON_LISTENING_KINDS: ReadonlySet<number> = new Set([1, 2]);

/** Who is in the call, as far as playing a soundboard sound cares. */
export interface SoundboardAudience {
  senderConnected: boolean;
  /** Someone else there can't play sounds from events. */
  hasLegacyListener: boolean;
}

@Injectable()
export class LivekitService {
  private readonly logger = new Logger(LivekitService.name);

  constructor(
    private readonly configService: ConfigService,
    @Inject(ROOM_SERVICE_CLIENT)
    private readonly roomServiceClient: RoomServiceClient | null,
  ) {}

  /**
   * @param sessionId - The caller's auth session (JWT `sid`), recorded in a
   *   signed attribute so revoking that session (logout, "revoke session")
   *   removes this participant and nobody else. Absent for tokens issued
   *   outside a session.
   */
  async generateToken(
    createTokenDto: CreateTokenDto,
    sessionId?: string,
    publish: PublishGrant = FULL_PUBLISH_GRANT,
  ): Promise<TokenResponseDto> {
    const { identity, roomId, name, ttl } = createTokenDto;
    if (hasRecorderIdentity(identity)) {
      // Reserved for the replay recorder (never a user id)
      throw new LivekitException(
        'Invalid participant identity',
        HttpStatus.BAD_REQUEST,
      );
    }

    const apiKey = this.configService.get<string>('LIVEKIT_API_KEY');
    const apiSecret = this.configService.get<string>('LIVEKIT_API_SECRET');
    const livekitUrl = this.configService.get<string>('LIVEKIT_URL');

    if (!apiKey || !apiSecret) {
      this.logger.error('LiveKit API key or secret not configured');
      throw new LivekitException(
        'LiveKit credentials not configured',
        HttpStatus.INTERNAL_SERVER_ERROR,
      );
    }

    try {
      const tokenTtl = ttl || 3600; // Default to 1 hour
      const token = new AccessToken(apiKey, apiSecret, {
        identity,
        name: name || identity,
        ttl: tokenTtl,
        // The server owns the metadata (setDeafenMetadata). This preset is
        // byte for byte what clients before that set on join, so their
        // setMetadata resolves at once instead of failing the join.
        metadata: JSON.stringify({ isDeafened: false }),
        // Signed issue time and session, checked by the participant_joined
        // webhook (LivekitAccessService) against the user's revocation
        // cutoff and the revoked sessions, and used by session revocation
        // to find this session's participants
        attributes: {
          [LIVEKIT_ISSUED_AT_ATTRIBUTE]: signIssuedAt(
            apiSecret,
            identity,
            Date.now(),
          ),
          ...(sessionId
            ? {
                [LIVEKIT_SESSION_ATTRIBUTE]: signSessionId(
                  apiSecret,
                  identity,
                  sessionId,
                ),
              }
            : {}),
          ...(createTokenDto.soundEvents
            ? { [LIVEKIT_SOUND_EVENTS_ATTRIBUTE]: '1' }
            : {}),
          ...(createTokenDto.replayNotice
            ? { [LIVEKIT_REPLAY_NOTICE_ATTRIBUTE]: '1' }
            : {}),
        },
      });

      // The soundboard's source (UNKNOWN) can't be named in a JWT grant: the
      // server SDK's converter throws for it. Leave it out here — the
      // participant_joined webhook applies the full grant, UNKNOWN included,
      // through the admin API, which does carry it (#659).
      const tokenSources = publish.canPublishSources?.filter(
        (source) => source !== TrackSource.UNKNOWN,
      );

      // Grant permissions for the room
      token.addGrant({
        room: roomId,
        roomJoin: true,
        // From the channel's voice capabilities (SPEAK/VIDEO/SCREEN_SHARE,
        // timeouts): see publishGrantFor
        canPublish: publish.canPublish,
        ...(tokenSources?.length ? { canPublishSources: tokenSources } : {}),
        canSubscribe: true,
        // Nothing uses data messages. Left out, it would follow canPublish.
        canPublishData: false,
        // No canUpdateOwnMetadata: it would let the participant rename
        // themselves and rewrite the signed attributes above (session
        // revocation finds participants by them). Deafen state is set by the
        // server (setDeafenMetadata).
      });

      const jwt = await token.toJwt();

      this.logger.log(`Generated token for user ${identity} in room ${roomId}`);

      const response: TokenResponseDto = {
        token: jwt,
        identity,
        roomId,
        url: livekitUrl,
        expiresAt: new Date(Date.now() + tokenTtl * 1000),
        soundEvents: true,
      };

      return response;
    } catch (error) {
      this.logger.error('Failed to generate LiveKit token', error);
      throw new LivekitException(
        'Failed to generate token',
        HttpStatus.INTERNAL_SERVER_ERROR,
      );
    }
  }

  /**
   * Get LiveKit server connection information
   */
  getConnectionInfo(): { url?: string } {
    const livekitUrl = this.configService.get<string>('LIVEKIT_URL');
    return { url: livekitUrl };
  }

  /**
   * Validate LiveKit configuration
   */
  validateConfiguration(): boolean {
    const apiKey = this.configService.get<string>('LIVEKIT_API_KEY');
    const apiSecret = this.configService.get<string>('LIVEKIT_API_SECRET');
    const livekitUrl = this.configService.get<string>('LIVEKIT_URL');

    if (!apiKey || !apiSecret || !livekitUrl) {
      this.logger.warn('LiveKit configuration incomplete');
      return false;
    }

    this.logger.log('LiveKit configuration validated successfully');
    return true;
  }

  /**
   * Remove a participant from a LiveKit room.
   * Errors are swallowed — the caller (e.g. ban/kick) must succeed regardless of LiveKit state.
   */
  async removeParticipant(
    roomId: string,
    participantIdentity: string,
  ): Promise<void> {
    if (!this.roomServiceClient) {
      this.logger.warn(
        'LiveKit credentials not configured, cannot remove participant',
      );
      return;
    }

    try {
      await withTimeout(
        this.roomServiceClient.removeParticipant(roomId, participantIdentity),
        `removeParticipant ${roomId}/${participantIdentity}`,
      );
      this.logger.log(
        `Removed participant ${participantIdentity} from room ${roomId}`,
      );
    } catch (error) {
      this.logger.warn(
        `Failed to remove participant ${participantIdentity} from room ${roomId}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
    }
  }

  /**
   * Close a LiveKit room for everyone in it. Best effort: a room that doesn't
   * exist, an unreachable server or missing credentials are logged, never
   * thrown — the caller (e.g. channel deletion) must succeed regardless of
   * LiveKit state.
   */
  async deleteRoom(roomId: string): Promise<void> {
    if (!this.roomServiceClient) {
      this.logger.warn(
        `LiveKit credentials not configured, cannot delete room ${roomId}`,
      );
      return;
    }

    try {
      await withTimeout(
        this.roomServiceClient.deleteRoom(roomId),
        `deleteRoom ${roomId}`,
      );
      this.logger.log(`Deleted LiveKit room ${roomId}`);
    } catch (error) {
      this.logger.warn(
        `Failed to delete LiveKit room ${roomId}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
    }
  }

  /**
   * Disconnect a participant from a room, removing them from the call but not
   * the community: they may rejoin. Unlike removeParticipant (best effort for
   * bans and kicks), this reports the outcome: 404 when they are not
   * connected, 500 when LiveKit fails.
   *
   * The participant_left webhook clears their presence and tells the room, so
   * no presence bookkeeping happens here.
   */
  async disconnectParticipant(
    roomId: string,
    participantIdentity: string,
  ): Promise<void> {
    if (!this.roomServiceClient) {
      throw new LivekitException(
        'LiveKit credentials not configured',
        HttpStatus.INTERNAL_SERVER_ERROR,
      );
    }

    try {
      await withTimeout(
        this.roomServiceClient.removeParticipant(roomId, participantIdentity),
        `removeParticipant ${roomId}/${participantIdentity}`,
      );
      this.logger.log(
        `Removed participant ${participantIdentity} from room ${roomId}`,
      );
    } catch (error) {
      // LiveKit answers 404 when the identity isn't in the room, or the room
      // doesn't exist (nobody is connected): a client error, not our fault
      if (
        error instanceof Error &&
        (error as Error & { status?: unknown }).status === 404
      ) {
        throw new LivekitException(
          'Participant is not in this voice channel',
          HttpStatus.NOT_FOUND,
        );
      }
      this.logger.error(
        `Failed to remove participant ${participantIdentity} from room ${roomId}`,
        error,
      );
      throw new LivekitException(
        'Failed to remove participant from the call',
        HttpStatus.INTERNAL_SERVER_ERROR,
      );
    }
  }

  /**
   * Identities of the participants connected to one LiveKit room. Best
   * effort: a room that doesn't exist (nobody connected), an unreachable or
   * an unconfigured LiveKit yields [].
   */
  async listParticipantIdentities(roomId: string): Promise<string[]> {
    if (!this.roomServiceClient) return [];
    try {
      const participants = await withTimeout(
        this.roomServiceClient.listParticipants(roomId),
        `listParticipants ${roomId}`,
      );
      // The replay recorder isn't a user (see isReplayRecorderParticipant)
      return participants
        .filter((p) => !isReplayRecorderParticipant(p))
        .map((p) => p.identity);
    } catch (error) {
      this.logger.debug(
        `Could not list participants of room ${roomId}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
      return [];
    }
  }

  /**
   * The soundboard's look at a room, in one LiveKit call. The replay recorder
   * and ingress/egress participants don't listen. Null when LiveKit can't say
   * (unreachable, slow, unconfigured).
   */
  async soundboardAudience(
    roomId: string,
    senderIdentity: string,
  ): Promise<SoundboardAudience | null> {
    if (!this.roomServiceClient) return null;
    try {
      const participants = await withTimeout(
        this.roomServiceClient.listParticipants(roomId),
        `listParticipants ${roomId}`,
        SOUNDBOARD_AUDIENCE_TIMEOUT_MS,
      );
      return {
        senderConnected: participants.some(
          (p) => p.identity === senderIdentity,
        ),
        hasLegacyListener: participants.some(
          (p) =>
            p.identity !== senderIdentity &&
            !NON_LISTENING_KINDS.has(p.kind) &&
            !isReplayRecorderParticipant(p) &&
            p.attributes?.[LIVEKIT_SOUND_EVENTS_ATTRIBUTE] !== '1',
        ),
      };
    } catch (error) {
      // No such room: nobody is connected
      if ((error as { status?: unknown } | null)?.status === 404) {
        return { senderConnected: false, hasLegacyListener: false };
      }
      this.logger.warn(
        `Could not look up the soundboard audience of room ${roomId}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
      return null;
    }
  }

  /**
   * Who is connected to a room right now, by identity: empty when LiveKit says
   * nobody is (or there is no such room), null when it can't tell (unreachable,
   * unconfigured), so callers can fail open on a LiveKit blip.
   */
  async roomSessions(
    roomId: string,
  ): Promise<Map<string, LivekitSession> | null> {
    if (!this.roomServiceClient) return null;
    try {
      const participants = await withTimeout(
        this.roomServiceClient.listParticipants(roomId),
        `listParticipants ${roomId}`,
      );
      return new Map(
        participants.map(({ identity, sid, joinedAt, attributes }) => [
          identity,
          {
            sid,
            joinedAt: Number(joinedAt) * 1000,
            ...(attributes?.[LIVEKIT_REPLAY_NOTICE_ATTRIBUTE] === '1'
              ? { replayNotice: true as const }
              : {}),
          },
        ]),
      );
    } catch (error) {
      // LiveKit's own answer; a bare 404 may come from a proxy in between
      if ((error as { code?: unknown } | null)?.code === 'not_found') {
        return new Map();
      }
      this.logger.warn(
        `Could not ask LiveKit who is in room ${roomId}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
      return null;
    }
  }

  /**
   * The LiveKit rooms a participant identity is currently in, asked of
   * LiveKit itself (every room, then its participants), so it also finds
   * rooms no presence index knows about (e.g. DM calls whose presence
   * expired). Best effort: rooms that can't be listed are skipped, and an
   * unreachable or unconfigured LiveKit yields [].
   */
  async listParticipantRooms(
    participantIdentity: string,
  ): Promise<LivekitParticipantRoom[]> {
    const client = this.roomServiceClient;
    if (!client) return [];

    try {
      const rooms = await withTimeout(client.listRooms(), 'listRooms');
      const results = await Promise.allSettled(
        rooms.map(async (room) => {
          const participants = await withTimeout(
            client.listParticipants(room.name),
            `listParticipants ${room.name}`,
          );
          const participant = participants.find(
            (p) => p.identity === participantIdentity,
          );
          return participant
            ? { roomName: room.name, attributes: participant.attributes ?? {} }
            : null;
        }),
      );
      const found: LivekitParticipantRoom[] = [];
      for (const result of results) {
        if (result.status === 'fulfilled') {
          if (result.value) found.push(result.value);
        } else {
          this.logger.warn(
            `Failed to list participants of a LiveKit room: ${String(result.reason)}`,
          );
        }
      }
      return found;
    } catch (error) {
      this.logger.warn(
        `Failed to list LiveKit rooms: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
      return [];
    }
  }

  /**
   * Set a participant's `{ isDeafened }` metadata, which clients show on
   * their tiles. Participants can't set their own (no canUpdateOwnMetadata),
   * so they ask the server. False, never a throw, when they aren't in the
   * room (LiveKit 404s) or LiveKit fails: the deafen itself is local.
   */
  async setDeafenMetadata(
    roomId: string,
    identity: string,
    isDeafened: boolean,
  ): Promise<boolean> {
    if (!this.roomServiceClient) return false;
    try {
      await withTimeout(
        this.roomServiceClient.updateParticipant(roomId, identity, {
          metadata: JSON.stringify({ isDeafened }),
        }),
        `updateParticipant ${roomId}/${identity}`,
      );
      return true;
    } catch (error) {
      if ((error as { status?: unknown } | null)?.status !== 404) {
        this.logger.warn(
          `Could not set the deafen state of ${identity} in room ${roomId}: ${
            error instanceof Error ? error.message : String(error)
          }`,
        );
      }
      return false;
    }
  }

  /**
   * Changes what a connected participant may publish (e.g. a timeout makes
   * them listen-only, a server mute takes the microphone). LiveKit
   * unpublishes tracks the new grant no longer allows.
   *
   * Throws 404 (LivekitException) when the participant or room is gone, and
   * 500 when LiveKit fails otherwise: callers that remember the change
   * (the mute endpoint) only record it once the room actually accepted it.
   * Without credentials there is nothing to update, so this is a no-op.
   */
  async updatePublishPermissions(
    roomId: string,
    identity: string,
    publish: PublishGrant,
  ): Promise<void> {
    if (!this.roomServiceClient) return;
    try {
      await withTimeout(
        // No metadata (LiveKit keeps the current one, e.g. deafen state) and,
        // as in the token, no canUpdateMetadata or canPublishData
        this.roomServiceClient.updateParticipant(roomId, identity, undefined, {
          canSubscribe: true,
          canPublish: publish.canPublish,
          canPublishSources: publish.canPublishSources ?? [],
        }),
        `updateParticipant ${roomId}/${identity}`,
      );
      this.logger.log(
        `Updated publish permissions of ${identity} in room ${roomId}: ${publish.canPublish ? (publish.canPublishSources ?? 'all').toString() : 'none'}`,
      );
    } catch (error) {
      // 404: the identity isn't in the room, or the room is gone. Callers
      // decide whether that matters (lifting a mute doesn't).
      if (
        error instanceof Error &&
        (error as Error & { status?: unknown }).status === 404
      ) {
        throw new LivekitException(
          'Participant is not in this voice channel',
          HttpStatus.NOT_FOUND,
        );
      }
      this.logger.error(
        `Could not update publish permissions of ${identity} in room ${roomId}: ${error instanceof Error ? error.message : String(error)}`,
      );
      throw new LivekitException(
        'Failed to update the participant publish permissions',
        HttpStatus.INTERNAL_SERVER_ERROR,
      );
    }
  }

  /**
   * Mute a participant's microphone tracks in a room.
   *
   * There is deliberately no unmute direction: LiveKit refuses a server-side
   * unmute unless the room enables it (`enable_remote_unmute`, off by
   * default), and a moderator lifting a mute must not reach into someone's
   * live microphone anyway. Lifting a server mute restores the publish grant
   * instead, and the user unmutes themselves.
   */
  async muteParticipant(
    roomId: string,
    participantIdentity: string,
  ): Promise<void> {
    if (!this.roomServiceClient) {
      throw new LivekitException(
        'LiveKit credentials not configured',
        HttpStatus.INTERNAL_SERVER_ERROR,
      );
    }

    try {
      const participant = await withTimeout(
        this.roomServiceClient.getParticipant(roomId, participantIdentity),
        `getParticipant ${roomId}/${participantIdentity}`,
      );

      for (const track of participant.tracks) {
        if (track.source === TrackSource.MICROPHONE) {
          await withTimeout(
            this.roomServiceClient.mutePublishedTrack(
              roomId,
              participantIdentity,
              track.sid,
              true,
            ),
            `mutePublishedTrack ${roomId}/${participantIdentity}`,
          );
        }
      }

      this.logger.log(
        `Muted participant ${participantIdentity} in room ${roomId}`,
      );
    } catch (error) {
      // LiveKit answers 404 (ServerError status) when the identity isn't in
      // the room, or the room doesn't exist (nobody is connected): a client
      // error, not a server fault
      if (
        error instanceof Error &&
        (error as Error & { status?: unknown }).status === 404
      ) {
        throw new LivekitException(
          'Participant is not in this voice channel',
          HttpStatus.NOT_FOUND,
        );
      }
      this.logger.error(
        `Failed to mute participant ${participantIdentity} in room ${roomId}`,
        error,
      );
      throw new LivekitException(
        'Failed to mute participant',
        HttpStatus.INTERNAL_SERVER_ERROR,
      );
    }
  }
}
