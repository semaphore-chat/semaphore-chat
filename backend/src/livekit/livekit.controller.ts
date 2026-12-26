import {
  Controller,
  Get,
  Post,
  Put,
  Delete,
  Body,
  UseGuards,
  Req,
  Res,
  Query,
  Param,
  HttpCode,
  HttpStatus,
  Logger,
  NotFoundException,
  ParseUUIDPipe,
  ForbiddenException,
} from '@nestjs/common';
import {
  ApiOkResponse,
  ApiCreatedResponse,
  ApiAcceptedResponse,
} from '@nestjs/swagger';
import { Throttle, ThrottlerException } from '@nestjs/throttler';
import { Response } from 'express';
import { LivekitService } from './livekit.service';
import { LivekitException } from './exceptions/livekit.exception';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { LivekitAccessService } from './livekit-access.service';
import { DatabaseService } from '@/database/database.service';
import { assertNotBlockedInDm } from '@/common/utils/user-block.utils';
import { FULL_PUBLISH_GRANT, publishGrantFor } from './publish-grant.util';
import { LivekitReplayService } from './livekit-replay.service';
import { ReplayBusyException } from './exceptions/replay-busy.exception';
import { ClipLibraryService } from './clip-library.service';
import { ClipUploadService } from './clip-upload.service';
import {
  RegisterClipDto,
  RegisterClipResponseDto,
} from './dto/register-clip.dto';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import { CreateTokenDto } from './dto/create-token.dto';
import { MuteParticipantDto } from './dto/mute-participant.dto';
import { RemoveParticipantDto } from './dto/remove-participant.dto';
import { StartReplayBufferDto } from './dto/start-replay-buffer.dto';
import {
  CaptureReplayDto,
  StreamReplayDto,
  SessionInfoResponseDto,
  CaptureReplayResponseDto,
  CaptureReplayJobResponseDto,
  ReplaySnapshotResponseDto,
} from './dto/capture-replay.dto';
import {
  UpdateClipDto,
  ShareClipDto,
  ClipResponseDto,
  ShareClipResponseDto,
} from './dto/clip-library.dto';
import { TokenResponseDto } from './dto/token-response.dto';
import {
  ConnectionInfoResponseDto,
  LivekitHealthResponseDto,
  StartReplayResponseDto,
  StopReplayResponseDto,
} from './dto/livekit-response.dto';
import { StorageService } from '@/storage/storage.service';
import { SuccessResponseDto } from '@/common/dto/common-response.dto';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { RbacGuard } from '@/auth/rbac.guard';
import { RequiredActions } from '@/auth/rbac-action.decorator';
import { RbacActions } from '@prisma/client';
import {
  RbacResource,
  RbacResourceType,
  ResourceIdSource,
} from '@/auth/rbac-resource.decorator';
import { AuthenticatedRequest } from '@/types';
import { JwtService } from '@nestjs/jwt';
import { extractAccessToken } from '@/auth/access-token-extractor';
import type { AccessTokenClaims } from '@/auth/token-blacklist.service';
import { STORED_FILE_CSP } from '@/file/file-disposition';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { sendPreview } from './replay-preview-response';

/** Preview reads one user may have in progress, per API process */
const PREVIEW_READS_PER_USER = 16;

/** Rate limit tracker: the signed-in user (the auth guard runs first) */
const byUser = (req: Record<string, unknown>): string =>
  (req.user as AuthenticatedRequest['user']).id;

@Controller('livekit')
@UseGuards(JwtAuthGuard, RbacGuard)
export class LivekitController {
  private readonly logger = new Logger(LivekitController.name);

  /**
   * Users with a replay download in flight. Each one holds a whole clip of
   * temporary disk, so a user gets one at a time (429 for a second).
   */
  private readonly replayDownloads = new Set<string>();
  /** Preview reads in progress, by user */
  private readonly previewReads = new Map<string, number>();

  constructor(
    private readonly livekitService: LivekitService,
    private readonly livekitReplayService: LivekitReplayService,
    private readonly clipLibraryService: ClipLibraryService,
    private readonly clipUploadService: ClipUploadService,
    private readonly storageService: StorageService,
    private readonly voicePresenceService: VoicePresenceService,
    private readonly jwtService: JwtService,
    private readonly channelAccessService: ChannelAccessService,
    private readonly livekitAccessService: LivekitAccessService,
    private readonly databaseService: DatabaseService,
  ) {}

  /**
   * The participant in a token is who's asking, with their account's name.
   * Neither comes from the request: other participants see that name on their
   * tile, so a client-chosen one could pose as anybody.
   */
  private participantOf(dto: CreateTokenDto, req: AuthenticatedRequest) {
    return {
      ...dto,
      identity: req.user.id,
      name: req.user.displayName || req.user.username,
    };
  }

  /**
   * The auth session (`sid`) of the access token JwtAuthGuard authenticated
   * this request with: the same token (same extractor), already verified, so
   * decoding it is enough. Undefined for tokens without a session.
   */
  private sessionIdOf(req: AuthenticatedRequest): string | undefined {
    const token = extractAccessToken(req);
    if (!token) return undefined;
    const claims = this.jwtService.decode<AccessTokenClaims | null>(token);
    return typeof claims?.sid === 'string' ? claims.sid : undefined;
  }

  @Post('token')
  @RequiredActions(RbacActions.JOIN_CHANNEL)
  @RbacResource({
    type: RbacResourceType.CHANNEL,
    idKey: 'roomId',
    source: ResourceIdSource.BODY,
  })
  @ApiCreatedResponse({ type: TokenResponseDto })
  async generateToken(
    @Body() createTokenDto: CreateTokenDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<TokenResponseDto> {
    const tokenDto = this.participantOf(createTokenDto, req);
    // What they may publish follows their channel voice capabilities
    // (SPEAK/VIDEO/SCREEN_SHARE overwrites, community timeouts) and any
    // server mute a moderator set
    const caps = await this.channelAccessService.channelCapabilities(
      req.user.id,
      createTokenDto.roomId,
    );
    // No such channel: only an instance owner gets here (the guard stops
    // everyone else), and a DM id is what dm-token and its membership check
    // are for.
    if (!caps) throw new NotFoundException('Channel not found');
    // Access can be taken away between the guard's check and this read
    if (!caps.connect) {
      throw new ForbiddenException('You may not join this channel');
    }
    return this.livekitService.generateToken(
      tokenDto,
      this.sessionIdOf(req),
      publishGrantFor(
        caps,
        await this.voicePresenceService.isServerMuted(
          createTokenDto.roomId,
          req.user.id,
        ),
      ),
    );
  }

  @Post('dm-token')
  @RequiredActions(RbacActions.READ_MESSAGE)
  @RbacResource({
    type: RbacResourceType.DM_GROUP,
    idKey: 'roomId',
    source: ResourceIdSource.BODY,
  })
  @ApiCreatedResponse({ type: TokenResponseDto })
  async generateDmToken(
    @Body() createTokenDto: CreateTokenDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<TokenResponseDto> {
    // The guard lets instance owners through; a DM call is for its members
    await this.livekitAccessService.assertDmMember(
      req.user.id,
      createTokenDto.roomId,
    );
    await assertNotBlockedInDm(
      this.databaseService,
      req.user.id,
      createTokenDto.roomId,
    );
    const tokenDto = this.participantOf(createTokenDto, req);
    // DM calls: timeouts are community-scoped, so DMs publish freely
    return this.livekitService.generateToken(
      tokenDto,
      this.sessionIdOf(req),
      FULL_PUBLISH_GRANT,
    );
  }

  @Post('channels/:channelId/mute-participant')
  @HttpCode(HttpStatus.OK)
  @RequiredActions(RbacActions.MUTE_PARTICIPANT)
  @RbacResource({
    type: RbacResourceType.CHANNEL,
    idKey: 'channelId',
    source: ResourceIdSource.PARAM,
  })
  @ApiOkResponse({ type: SuccessResponseDto })
  async muteParticipant(
    @Param('channelId') channelId: string,
    @Body() dto: MuteParticipantDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<{ success: boolean }> {
    await this.channelAccessService.assertMayModerateParticipant(
      req.user,
      channelId,
      dto.participantIdentity,
    );

    // Lifting a mute never touches tracks: LiveKit won't turn someone's mic back
    // on for them, and they may have left since (a mute outlives the call). It
    // gives the microphone back; the user unmutes when they want to.
    if (dto.mute) {
      await this.livekitService.muteParticipant(
        channelId,
        dto.participantIdentity,
      );
    }

    // Muting the track alone doesn't hold: the client can unmute it, or
    // publish a new one. The mute also takes the microphone out of what they
    // may publish, now and on every later join — and lifting it gives the
    // microphone back. Only once LiveKit accepted the new grant do we record
    // and announce the change.
    const caps = await this.channelAccessService.channelCapabilities(
      dto.participantIdentity,
      channelId,
    );
    try {
      await this.livekitService.updatePublishPermissions(
        channelId,
        dto.participantIdentity,
        caps ? publishGrantFor(caps, dto.mute) : { canPublish: false },
      );
    } catch (error) {
      // Lifting a mute after they left the call (or the room closed): there
      // is no live grant to restore, and their next join computes it from the
      // stored mute state, so clearing that state is all that is left.
      const gone =
        error instanceof LivekitException && error.getStatus() === 404;
      if (dto.mute || !gone) throw error;
    }
    await this.voicePresenceService.setServerMuted(
      channelId,
      dto.participantIdentity,
      dto.mute,
    );
    await this.voicePresenceService.updateServerMuteState(
      channelId,
      dto.participantIdentity,
      dto.mute,
    );
    return { success: true };
  }

  /**
   * Remove someone from this voice call only: they leave the LiveKit room but
   * stay a community member, and may rejoin. The participant_left webhook
   * announces the leave and clears their presence.
   */
  @Post('channels/:channelId/remove-participant')
  @HttpCode(HttpStatus.OK)
  @RequiredActions(RbacActions.MUTE_PARTICIPANT)
  @RbacResource({
    type: RbacResourceType.CHANNEL,
    idKey: 'channelId',
    source: ResourceIdSource.PARAM,
  })
  @ApiOkResponse({ type: SuccessResponseDto })
  async removeParticipant(
    @Param('channelId') channelId: string,
    @Body() dto: RemoveParticipantDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<{ success: boolean }> {
    await this.channelAccessService.assertMayModerateParticipant(
      req.user,
      channelId,
      dto.participantIdentity,
      'remove',
    );
    await this.livekitService.disconnectParticipant(
      channelId,
      dto.participantIdentity,
    );
    return { success: true };
  }

  @Get('connection-info')
  @ApiOkResponse({ type: ConnectionInfoResponseDto })
  @CheckedElsewhere('LiveKit URL only, no user data')
  getConnectionInfo(): ConnectionInfoResponseDto {
    return this.livekitService.getConnectionInfo();
  }

  @Get('health')
  @ApiOkResponse({ type: LivekitHealthResponseDto })
  @CheckedElsewhere('a yes/no on configuration')
  validateConfiguration(): LivekitHealthResponseDto {
    const isValid = this.livekitService.validateConfiguration();
    return {
      status: isValid ? 'healthy' : 'unhealthy',
      configured: isValid,
    };
  }

  /**
   * Start the replay buffer (the replay recorder) for a screen share
   */
  @Post('replay/start')
  @RequiredActions(RbacActions.JOIN_CHANNEL, RbacActions.CAPTURE_REPLAY)
  @RbacResource({
    type: RbacResourceType.CHANNEL,
    idKey: 'channelId',
    source: ResourceIdSource.BODY,
  })
  @ApiCreatedResponse({ type: StartReplayResponseDto })
  async startReplayBuffer(
    @Body() dto: StartReplayBufferDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<StartReplayResponseDto> {
    return this.livekitReplayService.startReplayBuffer({
      userId: req.user.id,
      channelId: dto.channelId,
      videoTrackId: dto.videoTrackId,
      audioTrackId: dto.audioTrackId,
    });
  }

  /**
   * Stop the current user's replay buffer
   */
  @Post('replay/stop')
  @ApiCreatedResponse({ type: StopReplayResponseDto })
  @CheckedElsewhere('own replay session only')
  async stopReplayBuffer(
    @Req() req: AuthenticatedRequest,
  ): Promise<StopReplayResponseDto> {
    return this.livekitReplayService.stopReplayBuffer(req.user.id);
  }

  /**
   * Stream a replay clip directly (download-only, no persistence)
   * Creates a temporary file, streams it, and deletes it after streaming completes.
   * One download per user at a time: each holds a whole clip of temp disk.
   */
  @Get('replay/stream')
  @ApiOkResponse({
    description: 'MP4 replay clip download',
    content: {
      'video/mp4': { schema: { type: 'string', format: 'binary' } },
    },
  })
  @CheckedElsewhere('own replay session only')
  async streamReplay(
    @Query() query: StreamReplayDto,
    @Req() req: AuthenticatedRequest,
    @Res() res: Response,
  ): Promise<void> {
    const userId = req.user.id;
    if (this.replayDownloads.has(userId)) {
      throw new ThrottlerException(
        'A replay download is already in progress. Wait for it to finish.',
      );
    }
    this.replayDownloads.add(userId);

    let tempPath: string | null = null;
    let deletion: Promise<void> | null = null;
    /** Removes the temp file once, whichever path gets here first. */
    const deleteTempFile = (): Promise<void> => {
      if (!tempPath) return Promise.resolve();
      deletion ??= this.storageService
        .deleteFile(tempPath)
        .catch((cleanupError) => {
          // Log but don't throw: the stream outcome stands, and a leftover
          // file in /tmp is better than a 500 after the clip went out.
          this.logger.error('Failed to cleanup temp file:', cleanupError);
        });
      return deletion;
    };

    try {
      try {
        tempPath = await this.livekitReplayService.streamReplay(userId, query);
      } catch (error) {
        if (error instanceof ReplayBusyException) {
          res.setHeader('Retry-After', String(error.retryAfterSeconds));
        }
        throw error;
      }
      const pathToSend = tempPath;

      const stats = await this.storageService.getFileStats(pathToSend);

      res.setHeader('Content-Type', 'video/mp4');
      res.setHeader('X-Content-Type-Options', 'nosniff');
      res.setHeader('Content-Security-Policy', STORED_FILE_CSP);
      res.setHeader(
        'Content-Disposition',
        `attachment; filename="replay-${Date.now()}.mp4"`,
      );
      res.setHeader('Content-Length', stats.size);

      // `close` fires after a completed response and when the client aborts;
      // the sendFile callback covers a failure before the stream starts.
      res.once('close', () => {
        void deleteTempFile();
      });
      await new Promise<void>((resolve) => {
        res.once('close', resolve);
        res.sendFile(pathToSend, (err) => {
          if (err) {
            this.logger.error('Error streaming replay file:', err);
          }
          resolve();
        });
      });
    } finally {
      await deleteTempFile();
      this.replayDownloads.delete(userId);
    }
  }

  /**
   * Get session info for active replay buffer (for trim UI)
   */
  @Get('replay/session-info')
  @ApiOkResponse({ type: SessionInfoResponseDto })
  @CheckedElsewhere('own replay session only')
  async getSessionInfo(
    @Req() req: AuthenticatedRequest,
  ): Promise<SessionInfoResponseDto> {
    return this.livekitReplayService.getSessionInfo(req.user.id);
  }

  /**
   * Snapshot the replay buffer for the trim preview: an MP4 index over the
   * recorded chunks, no copy and no encode. 10 a minute, one at a time per
   * user (429 when another takes more than 10 s).
   */
  @Post('replay/preview/snapshot')
  @Throttle({
    short: { limit: 10, ttl: 60000 }, // 10 per minute
  })
  @ApiCreatedResponse({ type: ReplaySnapshotResponseDto })
  @CheckedElsewhere('own session; CAPTURE_REPLAY checked again')
  async createPreviewSnapshot(
    @Req() req: AuthenticatedRequest,
  ): Promise<ReplaySnapshotResponseDto> {
    return this.livekitReplayService.createPreviewSnapshot(req.user.id);
  }

  /** A preview snapshot, with range requests: MP4 (H.264/AAC). */
  @Get('replay/preview/snapshot/:snapshotId')
  // A player asks in many ranges; the global limits would cut a few seeks off
  @Throttle({
    short: { limit: 100, ttl: 1000, getTracker: byUser },
    medium: { limit: 600, ttl: 10000, getTracker: byUser },
    long: { limit: 3000, ttl: 60000, getTracker: byUser },
  })
  @ApiOkResponse({
    description: 'Preview snapshot (MP4)',
    content: {
      'video/mp4': { schema: { type: 'string', format: 'binary' } },
    },
  })
  @CheckedElsewhere('snapshot owner checked')
  async getPreviewSnapshot(
    @Param('snapshotId', ParseUUIDPipe) snapshotId: string,
    @Req() req: AuthenticatedRequest,
    @Res() res: Response,
  ): Promise<void> {
    const userId = req.user.id;
    const reads = this.previewReads.get(userId) ?? 0;
    if (reads >= PREVIEW_READS_PER_USER) {
      throw new ThrottlerException(
        'Too many replay preview requests at once. Wait a moment and try again.',
      );
    }
    this.previewReads.set(userId, reads + 1);
    try {
      await this.servePreview(snapshotId, req, res);
    } finally {
      const left = this.previewReads.get(userId)! - 1;
      if (left > 0) this.previewReads.set(userId, left);
      else this.previewReads.delete(userId);
    }
  }

  private async servePreview(
    snapshotId: string,
    req: AuthenticatedRequest,
    res: Response,
  ): Promise<void> {
    const { release, ...file } =
      await this.livekitReplayService.getPreviewSnapshot(
        req.user.id,
        snapshotId,
      );
    try {
      await sendPreview(req, res, file);
    } catch (error) {
      // The reader left: nothing to tell it
      const { code } = error as NodeJS.ErrnoException;
      if (
        code === 'ERR_STREAM_PREMATURE_CLOSE' ||
        code === 'ERR_STREAM_UNABLE_TO_PIPE'
      ) {
        return;
      }
      // Nothing sent yet: the usual error answer. Later: the connection is
      // closed already
      if (!res.headersSent) throw error;
      this.logger.error(`Error serving snapshot ${snapshotId}:`, error);
    } finally {
      await release();
    }
  }

  /**
   * Queue a clip and answer at once. The clip arrives as replayClipReady
   * (or replayClipFailed) on the user's socket.
   */
  @Post('replay/capture-async')
  @HttpCode(HttpStatus.ACCEPTED)
  @Throttle({
    short: { limit: 3, ttl: 60000 }, // 3 per minute
    long: { limit: 15, ttl: 3600000 }, // 15 per hour
  })
  @ApiAcceptedResponse({ type: CaptureReplayJobResponseDto })
  @CheckedElsewhere(
    'own session; CAPTURE_REPLAY and the destination checked again',
  )
  async captureReplayAsync(
    @Body() dto: CaptureReplayDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<CaptureReplayJobResponseDto> {
    return this.livekitReplayService.captureReplayAsync(req.user.id, dto);
  }

  /**
   * Capture a replay clip from the buffer and post to channel or DM
   * Rate limited: 3 per minute, 15 per hour to prevent abuse
   */
  @Post('replay/capture')
  @Throttle({
    short: { limit: 3, ttl: 60000 }, // 3 per minute
    long: { limit: 15, ttl: 3600000 }, // 15 per hour
  })
  @ApiCreatedResponse({ type: CaptureReplayResponseDto })
  @CheckedElsewhere(
    'own session; CAPTURE_REPLAY and the destination checked again',
  )
  async captureReplay(
    @Body() dto: CaptureReplayDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<CaptureReplayResponseDto> {
    return this.livekitReplayService.captureReplay(req.user.id, dto);
  }

  /**
   * Make a clip of an MP4 the app made and uploaded, and post it if asked
   */
  @Post('clips')
  @Throttle({
    short: { limit: 10, ttl: 60000 },
    long: { limit: 60, ttl: 3600000 },
  })
  @ApiCreatedResponse({ type: RegisterClipResponseDto })
  @CheckedElsewhere(
    'own upload; CAPTURE_REPLAY and the destination checked in the service',
  )
  async registerClip(
    @Body() dto: RegisterClipDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<RegisterClipResponseDto> {
    return this.clipUploadService.registerClip(req.user.id, dto);
  }

  /**
   * Get current user's clip library
   */
  @Get('clips')
  @ApiOkResponse({ type: [ClipResponseDto] })
  @CheckedElsewhere('own clips only')
  async getMyClips(
    @Req() req: AuthenticatedRequest,
  ): Promise<ClipResponseDto[]> {
    return this.clipLibraryService.getUserClips(req.user.id);
  }

  /**
   * Get public clips for a specific user (for profile viewing)
   */
  @Get('clips/user/:userId')
  @ApiOkResponse({ type: [ClipResponseDto] })
  @CheckedElsewhere('public clips of any user')
  async getUserPublicClips(
    @Param('userId') userId: string,
  ): Promise<ClipResponseDto[]> {
    return this.clipLibraryService.getPublicClips(userId);
  }

  /**
   * Update a clip (e.g., toggle public visibility)
   */
  @Put('clips/:clipId')
  @ApiOkResponse({ type: ClipResponseDto })
  @CheckedElsewhere('clip looked up by id and own user id')
  async updateClip(
    @Param('clipId') clipId: string,
    @Body() dto: UpdateClipDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<ClipResponseDto> {
    return this.clipLibraryService.updateClip(req.user.id, clipId, dto);
  }

  /**
   * Delete a clip from user's library
   */
  @Delete('clips/:clipId')
  @ApiOkResponse({ type: SuccessResponseDto })
  @CheckedElsewhere('clip looked up by id and own user id')
  async deleteClip(
    @Param('clipId') clipId: string,
    @Req() req: AuthenticatedRequest,
  ): Promise<{ success: boolean }> {
    await this.clipLibraryService.deleteClip(req.user.id, clipId);
    return { success: true };
  }

  /**
   * Share an existing clip to a channel or DM
   */
  @Post('clips/:clipId/share')
  @ApiCreatedResponse({ type: ShareClipResponseDto })
  @CheckedElsewhere('own clip; posting right checked on the destination')
  async shareClip(
    @Param('clipId') clipId: string,
    @Body() dto: ShareClipDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<ShareClipResponseDto> {
    return this.clipLibraryService.shareClip(req.user.id, clipId, dto);
  }
}
