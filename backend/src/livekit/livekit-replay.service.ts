import {
  Inject,
  Injectable,
  Logger,
  BadRequestException,
  ForbiddenException,
  HttpException,
  NotFoundException,
  OnModuleDestroy,
  PayloadTooLargeException,
} from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import {
  RoomServiceClient,
  ParticipantInfo,
  TrackType,
} from 'livekit-server-sdk';
import { EgressSession, RbacActions } from '@prisma/client';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import { PermissionsService } from '@/roles/permissions.service';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { RoomName } from '@/common/utils/room-name.util';
import { EventEmitter2, OnEvent } from '@nestjs/event-emitter';
import {
  ClipMessageCreateEvent,
  emitClipMessageCreate,
} from '@/common/events/clip-message.events';
import {
  VOICE_USER_LEFT,
  VoiceUserLeftEvent,
} from '@/common/events/voice-presence.events';
import { getErrorMessage } from '@/common/utils/error.utils';
import { ThumbnailService } from '@/file/thumbnail.service';
import { MediaDimensionsService } from '@/file/media-dimensions.service';
import { FfmpegService } from './ffmpeg.service';
import {
  CaptureReplayDto,
  StreamReplayDto,
  CaptureReplayResponseDto,
  ReplaySnapshotResponseDto,
} from './dto/capture-replay.dto';
import { createHash, randomUUID } from 'crypto';
import * as path from 'path';
import { ROOM_SERVICE_CLIENT } from './providers/room-service.provider';
import { withTimeout } from './livekit-request-timeout.util';
import {
  ClipAbandonedError,
  ReplayPassthroughService,
} from './replay-passthrough.service';
import { SNAPSHOT_PREVIEW } from './replay-media';
import type { PreviewFile } from './replay-preview-response';
import { clipFileName } from './clip-name';
import { SlotWaitTimeoutError } from '@/common/utils/process-slots.util';
import { ReplayBusyException } from './exceptions/replay-busy.exception';
import { assertH264Codec } from './replay-recorder.util';
import { ReplayClipFinalizeJobData } from '@/jobs/jobs.types';
import { promises as fsPromises } from 'fs';

/** How long a synchronous capture (old clients) waits for a clip. */
const SYNC_CLIP_WAIT_MS = 5 * 60 * 1000;

/**
 * When the buffer's first segments are looked for after a start, and how often
 * after that until they exist or the deadline passes. The recorder's first
 * chunk lands around 30 s, so one early look often finds the directory missing.
 */
const SEGMENT_CHECK_INITIAL_DELAY_MS = 15_000;
const SEGMENT_CHECK_RETRY_DELAY_MS = 10_000;
const SEGMENT_CHECK_DEADLINE_MS = 120_000;

/** What part of the buffer a replay request takes. */
type ReplayRange = Pick<
  CaptureReplayDto,
  'durationMinutes' | 'startSeconds' | 'endSeconds'
>;

/** One session's pending segment readiness check, cancelled when it stops. */
interface SegmentCheck {
  timer: NodeJS.Timeout;
  cancelled: boolean;
}
@Injectable()
export class LivekitReplayService implements OnModuleDestroy {
  private readonly logger = new Logger(LivekitReplayService.name);
  private readonly segmentsPath: string;
  private readonly clipsPath: string;

  /** How long a track just published may take to show in its participant. */
  private static readonly TRACK_LOOKUP_RETRIES = 4;
  private static readonly TRACK_LOOKUP_DELAY_MS = 500;

  /** Pending segment readiness checks per session, cancelled on stop and at shutdown. */
  private readonly segmentChecks = new Map<string, SegmentCheck>();

  constructor(
    @Inject(ROOM_SERVICE_CLIENT)
    private readonly roomServiceClient: RoomServiceClient,
    private readonly configService: ConfigService,
    private readonly databaseService: DatabaseService,
    private readonly storageService: StorageService,
    private readonly websocketService: WebsocketService,
    private readonly ffmpegService: FfmpegService,
    private readonly eventEmitter: EventEmitter2,
    private readonly thumbnailService: ThumbnailService,
    private readonly permissionsService: PermissionsService,
    private readonly storageQuotaService: StorageQuotaService,
    private readonly mediaDimensionsService: MediaDimensionsService,
    private readonly passthrough: ReplayPassthroughService,
  ) {
    // Load configuration
    // segmentsPath is now loaded from StorageService which handles prefix resolution
    this.segmentsPath = this.storageService.getSegmentsPrefix();

    // Convert clips path to absolute path for FFmpeg compatibility
    // Default must be absolute — relative paths resolve against process.cwd()
    // (/app/backend), but the uploads volume is mounted at /app/uploads.
    const rawClipsPath =
      this.configService.get<string>('REPLAY_CLIPS_PATH') ||
      '/app/uploads/replays';
    this.clipsPath = path.resolve(rawClipsPath);

    this.logger.log('LivekitReplayService initialized');
    this.logger.log(
      `Segments path (for reading): ${this.segmentsPath} (via StorageService)`,
    );
    this.logger.log(`Clips path: ${this.clipsPath}`);
  }

  onModuleDestroy(): void {
    for (const sessionId of [...this.segmentChecks.keys()]) {
      this.clearSegmentCheck(sessionId);
    }
  }

  /**
   * Start the replay buffer for a user's screen share.
   *
   * The room is the authorized channel's (LiveKit rooms are named after their
   * channel), and the tracks must be the caller's own: this records what they
   * publish, not what others do. The client only ever asks for its screen
   * share (useReplayBuffer). A share known not to be H.264 is refused; one
   * whose codec LiveKit hasn't listed yet starts, and the first recorder
   * chunk tells the codec.
   *
   * Automatically stops any existing active session for the user before
   * starting a new one.
   */
  async startReplayBuffer(params: {
    userId: string;
    channelId: string;
    videoTrackId: string;
    audioTrackId?: string;
  }) {
    const { userId, channelId, videoTrackId, audioTrackId } = params;
    const roomName = channelId;

    this.logger.log(
      `Starting replay buffer for user ${userId} in room ${roomName}`,
    );

    const checkTracks = async () => {
      const participant = await this.findOwnTracksParticipant(
        roomName,
        userId,
        videoTrackId,
        audioTrackId,
      );
      const codec = participant.tracks.find(
        (t) => t.sid === videoTrackId,
      )?.mimeType;
      // Empty is "not listed yet" and allowed; a listed codec must be H.264.
      assertH264Codec(codec);
      return codec;
    };
    await checkTracks();

    // One session per user. Looked up and created under one lock, so that two
    // starts at once don't both find none
    return this.passthrough.withStartLock(userId, async () => {
      // Again: this start may have waited, and a share that has stopped since
      // must not replace a newer one's recording
      const videoCodec = await checkTracks();
      const existingSession =
        await this.databaseService.egressSession.findFirst({
          where: {
            userId,
            status: 'active',
          },
        });

      if (existingSession) {
        this.logger.warn(
          `User ${userId} already has active session ${existingSession.egressId}, stopping it first`,
        );
        try {
          await this.stopReplayBuffer(userId);
        } catch (error) {
          // The recorder ended the session between the lookup above and the
          // stop's own lookup: there is nothing left to stop.
          if (!(error instanceof NotFoundException)) {
            throw error;
          }
        }
      }

      return this.startPassthroughBuffer({
        userId,
        channelId,
        roomName,
        videoTrackId,
        audioTrackId,
        videoCodec,
      });
    });
  }

  /**
   * The caller's LiveKit participant in this room, once it has the tracks they
   * asked to record, as the right kinds. A client learns a track's id as it is
   * published, so the server may take a moment to list it: asks a few times.
   * Anything else is refused, however it was meant: tracks in other rooms and
   * other people's tracks are not theirs to record.
   */
  private async findOwnTracksParticipant(
    roomName: string,
    userId: string,
    videoTrackId: string,
    audioTrackId?: string,
  ): Promise<ParticipantInfo> {
    const denied = () =>
      new ForbiddenException('You can only record your own tracks');

    for (let attempt = 0; ; attempt++) {
      let participant: ParticipantInfo;
      try {
        participant = await withTimeout(
          this.roomServiceClient.getParticipant(roomName, userId),
          `getParticipant ${roomName}/${userId}`,
        );
      } catch (error) {
        this.logger.warn(
          `Refusing replay for ${userId}: not in room ${roomName}: ${getErrorMessage(error)}`,
        );
        throw denied();
      }

      const has = (sid: string, type: TrackType) =>
        participant.tracks.some(
          (track) => track.sid === sid && track.type === type,
        );
      const last = attempt >= LivekitReplayService.TRACK_LOOKUP_RETRIES;
      if (
        has(videoTrackId, TrackType.VIDEO) &&
        (!audioTrackId || has(audioTrackId, TrackType.AUDIO))
      ) {
        return participant;
      }

      if (last) throw denied();
      await new Promise((resolve) =>
        setTimeout(resolve, LivekitReplayService.TRACK_LOOKUP_DELAY_MS),
      );
    }
  }

  /**
   * Using a recording is capturing, so CAPTURE_REPLAY is checked again: a deny
   * set (or access lost) after the recorder started applies from then on.
   */
  private async assertMayCapture(
    userId: string,
    channelId: string,
  ): Promise<void> {
    const allowed = await this.permissionsService.userHasChannelActions(
      userId,
      channelId,
      [RbacActions.CAPTURE_REPLAY],
    );
    if (!allowed) {
      throw new ForbiddenException(
        "You don't have permission to capture replays in this channel",
      );
    }
  }

  /**
   * The clip's destination has to be postable before the clip is encoded or
   * recorded, so a 403/404 leaves no file row, clip row or quota charge.
   */
  private async assertMayPostToDestination(
    userId: string,
    dto: {
      destination: string;
      targetChannelId?: string;
      targetDirectMessageGroupId?: string;
    },
  ): Promise<void> {
    if (dto.destination === 'channel' && dto.targetChannelId) {
      const channel = await this.databaseService.channel.findUnique({
        where: { id: dto.targetChannelId },
      });
      if (!channel) {
        throw new NotFoundException('That channel could not be found.');
      }
      // Posting a clip is sending a message with a file: the same channel
      // permissions as any message (overwrites, timeouts, private channels).
      const allowed = await this.permissionsService.userHasChannelActions(
        userId,
        dto.targetChannelId,
        [RbacActions.CREATE_MESSAGE, RbacActions.ATTACH_FILES],
      );
      if (!allowed) {
        throw new ForbiddenException(
          "You don't have permission to post in that channel.",
        );
      }
    }

    if (dto.destination === 'dm' && dto.targetDirectMessageGroupId) {
      const dmMember =
        await this.databaseService.directMessageGroupMember.findFirst({
          where: { groupId: dto.targetDirectMessageGroupId, userId },
        });
      if (!dmMember) {
        throw new ForbiddenException(
          "You don't have permission to post in that conversation.",
        );
      }
    }
  }

  /** Clips count against the capturer's quota, like any upload. */
  private quotaExceeded() {
    return new PayloadTooLargeException(
      'This clip would exceed your storage quota',
    );
  }

  /**
   * The buffer's user hears that it now holds segments. The recorder's first
   * chunk and the readiness check both send it; both are cheap invalidates.
   */
  notifySegmentsReady(
    sessionId: string,
    userId: string,
    channelId: string,
  ): void {
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.EGRESS_SEGMENTS_READY,
      { sessionId, channelId },
    );
  }

  /**
   * Look for the buffer's segments after `delayMs`, and retry until they exist,
   * the session ends, the deadline passes or the check is cleared. A directory
   * the recorder hasn't created yet is not an error: it is how a warming buffer
   * looks.
   */
  private scheduleSegmentCheck(
    sessionId: string,
    userId: string,
    channelId: string,
    deadline = Date.now() + SEGMENT_CHECK_DEADLINE_MS,
    delayMs = SEGMENT_CHECK_INITIAL_DELAY_MS,
  ): void {
    this.clearSegmentCheck(sessionId);
    const check: SegmentCheck = {
      cancelled: false,
      timer: undefined as unknown as NodeJS.Timeout,
    };
    check.timer = setTimeout(() => {
      void this.runSegmentCheck(sessionId, userId, channelId, check, deadline);
    }, delayMs);
    check.timer.unref();
    this.segmentChecks.set(sessionId, check);
  }

  /** Drop a session's pending check (it stopped, or the whole service is). */
  private clearSegmentCheck(sessionId: string): void {
    const check = this.segmentChecks.get(sessionId);
    if (!check) return;
    check.cancelled = true;
    clearTimeout(check.timer);
    this.segmentChecks.delete(sessionId);
  }

  private async runSegmentCheck(
    sessionId: string,
    userId: string,
    channelId: string,
    check: SegmentCheck,
    deadline: number,
  ): Promise<void> {
    let ready = false;
    try {
      ready = await this.checkAndNotifySegmentsReady(
        sessionId,
        userId,
        channelId,
      );
    } catch (error) {
      if ((error as NodeJS.ErrnoException)?.code !== 'ENOENT') {
        this.logger.warn(
          `Segment readiness check failed: ${getErrorMessage(error)}`,
        );
      }
    }

    if (check.cancelled || this.segmentChecks.get(sessionId) !== check) return;
    if (!ready && Date.now() + SEGMENT_CHECK_RETRY_DELAY_MS <= deadline) {
      this.scheduleSegmentCheck(
        sessionId,
        userId,
        channelId,
        deadline,
        SEGMENT_CHECK_RETRY_DELAY_MS,
      );
      return;
    }
    this.clearSegmentCheck(sessionId);
  }

  /** Whether the session's segments exist (and the user was told), or it ended. */
  private async checkAndNotifySegmentsReady(
    sessionId: string,
    userId: string,
    channelId: string,
  ): Promise<boolean> {
    const session = await this.databaseService.egressSession.findUnique({
      where: { id: sessionId },
      select: { status: true, segmentPath: true },
    });

    if (!session || session.status !== 'active') return true;

    // The recorder creates the directory with its first chunk; until then it
    // is absent, quietly. (listFiles logs ENOENT as an error, so ask first.)
    const segmentDir = this.storageService.resolveSegmentPath(
      session.segmentPath,
    );
    if (!(await this.storageService.directoryExists(segmentDir))) {
      return false;
    }

    const segments = await this.storageService.listFiles(segmentDir);
    if (segments.length === 0) return false;

    this.notifySegmentsReady(sessionId, userId, channelId);
    return true;
  }

  /**
   * Stop the replay buffer for a user.
   *
   * Finds the user's active session (in one channel, if given) and stops it.
   */
  async stopReplayBuffer(userId: string, channelId?: string) {
    this.logger.log(`Stopping replay buffer for user ${userId}`);

    // Find active session for user
    const session = await this.databaseService.egressSession.findFirst({
      where: {
        userId,
        status: 'active',
        ...(channelId ? { channelId } : {}),
      },
    });

    if (!session) {
      this.logger.warn(`No active session found for user ${userId}`);
      throw new NotFoundException(
        'No active replay found. Start screen sharing to record a replay.',
      );
    }

    this.clearSegmentCheck(session.id);
    return this.stopPassthroughBuffer(userId, session);
  }

  /**
   * Stop the replay buffer of a voice channel when its user leaves it.
   *
   * Fired by VoicePresenceService via a domain event so the voice-presence
   * module does not need to import the LiveKit module (which would create a
   * circular module dependency). Cleanup is best-effort: a missing session
   * (404) is expected and other errors are logged, never re-thrown.
   */
  @OnEvent(VOICE_USER_LEFT)
  async handleVoiceUserLeft({
    userId,
    channelId,
  }: VoiceUserLeftEvent): Promise<void> {
    try {
      await this.stopReplayBuffer(userId, channelId);
    } catch (error: unknown) {
      // Ignore if no session found (404), log other errors
      const isNotFoundError =
        error instanceof Error &&
        'status' in error &&
        (error as Error & { status: number }).status === 404;
      if (!isNotFoundError) {
        this.logger.warn(
          `Failed to stop replay buffer on voice leave for user ${userId}: ${getErrorMessage(error)}`,
        );
      }
    }
  }

  /**
   * A recording ended without a stop request: the share ended (the
   * recorder's `ended` event), or the recorder gave it up.
   */
  async endPassthroughSession(
    sessionId: string,
    status: 'stopped' | 'failed',
    errorMessage?: string,
  ): Promise<void> {
    const session = await this.databaseService.egressSession.findUnique({
      where: { id: sessionId },
    });
    if (!session) return;
    await this.endSession(session, status, errorMessage);
  }

  /** Close a session that ended by itself: its row, its files, the user's client. */
  private async endSession(
    session: EgressSession,
    status: 'stopped' | 'failed',
    errorMessage?: string,
  ): Promise<void> {
    this.clearSegmentCheck(session.id);

    // Don't update if already stopped/failed (idempotency)
    if (session.status !== 'active') {
      this.logger.debug(
        `Session ${session.id} already in status: ${session.status}, skipping update`,
      );
      return;
    }

    // Only while it is still active: of two paths ending it at once (a
    // recorder event and a stop), one goes on
    const { count } = await this.databaseService.egressSession.updateMany({
      where: { id: session.id, status: 'active' },
      data: {
        status,
        error: errorMessage,
        endedAt: new Date(),
      },
    });
    if (count === 0) {
      this.logger.debug(`Session ${session.id} was ended meanwhile`);
      return;
    }

    this.logger.log(
      `Session ${session.id} updated to status: ${status} for user ${session.userId}`,
    );

    await this.passthrough.stopRecording(session.id);
    await this.deleteChunkRows(session.id);

    // Delete entire session directory (cleanup chunks)
    // session.segmentPath is now relative, resolve it using StorageService
    try {
      await this.storageService.deleteSegmentDirectory(session.segmentPath, {
        recursive: true,
        force: true,
      });
      const resolvedPath = this.storageService.resolveSegmentPath(
        session.segmentPath,
      );
      this.logger.log(`Cleaned up segment directory: ${resolvedPath}`);
    } catch (cleanupError) {
      // Log but don't fail - cleanup is best-effort
      const resolvedPath = this.storageService.resolveSegmentPath(
        session.segmentPath,
      );
      this.logger.warn(
        `Failed to cleanup segments at ${resolvedPath}: ${getErrorMessage(cleanupError)}`,
      );
    }

    // Send WebSocket event to user
    // In Socket.IO, users join a room with their userId
    if (status === 'failed') {
      this.websocketService.sendToRoom(
        RoomName.user(session.userId),
        ServerEvents.REPLAY_BUFFER_FAILED,
        {
          sessionId: session.id,
          egressId: session.egressId,
          channelId: session.channelId,
          error: errorMessage || 'Unknown error',
        },
      );
      this.logger.log(
        `Sent REPLAY_BUFFER_FAILED event to user ${session.userId}`,
      );
    } else {
      this.websocketService.sendToRoom(
        RoomName.user(session.userId),
        ServerEvents.REPLAY_BUFFER_STOPPED,
        {
          sessionId: session.id,
          egressId: session.egressId,
          channelId: session.channelId,
        },
      );
      this.logger.log(
        `Sent REPLAY_BUFFER_STOPPED event to user ${session.userId}`,
      );
    }
  }

  /** The caller's active session, or 404. */
  private async requireActiveSession(userId: string): Promise<EgressSession> {
    const session = await this.databaseService.egressSession.findFirst({
      where: { userId, status: 'active' },
    });
    if (!session) {
      throw new NotFoundException(
        'No active replay found. Start screen sharing first.',
      );
    }
    return session;
  }

  /**
   * Stream a replay clip directly to the client (download-only, no persistence)
   * Creates a temporary file that should be deleted by the controller after streaming
   *
   * @param userId - ID of the user requesting the stream
   * @param range - How much of the buffer to take: a preset or a custom range
   * @returns Path to temporary MP4 file for streaming
   */
  async streamReplay(userId: string, range: StreamReplayDto): Promise<string> {
    this.logger.log(
      `Streaming ${this.describeRange(range)} replay for user ${userId}`,
    );

    const session = await this.requireActiveSession(userId);
    await this.assertMayCapture(userId, session.channelId);
    return this.streamPassthroughReplay(userId, session, range);
  }

  /** "2-minute preset" or "custom range 10s-40s", for the logs. */
  private describeRange(range: ReplayRange): string {
    return range.startSeconds !== undefined && range.endSeconds !== undefined
      ? `custom range ${range.startSeconds}s-${range.endSeconds}s`
      : `${range.durationMinutes}-minute preset`;
  }

  /**
   * Capture a replay clip from the buffer and post it to a channel or DM
   *
   * Takes the last N minutes of screen share segments, concatenates them into an MP4,
   * creates File and ReplayClip records, and posts a message with the clip attached.
   *
   * @param userId - ID of the user capturing the replay
   * @param dto - Capture request with duration and destination
   * @returns Response with clip info, download URL, and message ID
   */
  async captureReplay(
    userId: string,
    dto: CaptureReplayDto,
  ): Promise<CaptureReplayResponseDto> {
    this.logger.log(
      `Capturing ${this.describeRange(dto)} replay for user ${userId} (destination: ${dto.destination})`,
    );

    const session = await this.requireActiveSession(userId);
    await this.assertMayCapture(userId, session.channelId);

    // Check the destination before copying anything: a refused capture must
    // not leave an orphan clip behind or charge the quota.
    await this.assertMayPostToDestination(userId, dto);

    // Already at the quota: don't copy a clip that can't be kept
    if (!(await this.storageQuotaService.fitsQuota(userId, 0))) {
      throw this.quotaExceeded();
    }

    const jobId = await this.enqueuePassthroughClip(userId, session, dto);
    try {
      return await this.passthrough.waitForClip<CaptureReplayResponseDto>(
        jobId,
        SYNC_CLIP_WAIT_MS,
      );
    } catch (error) {
      throw new BadRequestException(
        error instanceof ClipAbandonedError
          ? `Could not make the clip: ${error.message}. Try a shorter clip.`
          : `Could not make the clip: ${getErrorMessage(error)}`,
      );
    }
  }

  /**
   * Turn a copied clip file into a clip: probe, quota, checksum, File and
   * ReplayClip rows, thumbnail, and the optional message.
   */
  private async finalizeClip(params: {
    userId: string;
    channelId: string;
    destination: 'library' | 'dm' | 'channel';
    targetChannelId?: string;
    targetDirectMessageGroupId?: string;
    clipPath: string;
    clipFilename: string;
    name?: string;
    estimatedDurationSeconds: number;
    requestedDurationSeconds: number;
  }): Promise<{ clip: CaptureReplayResponseDto; notPosted?: string }> {
    const {
      userId,
      channelId,
      destination,
      targetChannelId,
      targetDirectMessageGroupId,
      clipPath,
      clipFilename,
      name,
      estimatedDurationSeconds,
      requestedDurationSeconds,
    } = params;

    // 8. Get ACTUAL duration from FFmpeg probe (not estimated)
    let actualDurationSeconds: number;
    try {
      const actualDurationRaw =
        await this.ffmpegService.getVideoDuration(clipPath);
      actualDurationSeconds = Math.round(actualDurationRaw);
      // Fallback to estimated duration if probe fails or returns invalid value
      if (
        !Number.isFinite(actualDurationSeconds) ||
        actualDurationSeconds <= 0
      ) {
        this.logger.warn(
          `FFprobe returned invalid duration (${actualDurationRaw}), using estimated: ${estimatedDurationSeconds}s`,
        );
        actualDurationSeconds = estimatedDurationSeconds;
      }
    } catch (probeError) {
      this.logger.warn(
        `FFprobe failed, using estimated duration: ${estimatedDurationSeconds}s`,
        probeError,
      );
      actualDurationSeconds = estimatedDurationSeconds;
    }

    this.logger.log(
      `Actual video duration: ${actualDurationSeconds}s (estimated: ${estimatedDurationSeconds}s)`,
    );

    // 9. Get file stats and generate checksum
    const stats = await this.storageService.getFileStats(clipPath);
    if (!(await this.storageQuotaService.fitsQuota(userId, stats.size))) {
      await this.storageService.deleteFile(clipPath).catch((error) => {
        this.logger.warn(
          `Failed to remove clip over quota: ${getErrorMessage(error)}`,
        );
      });
      throw this.quotaExceeded();
    }
    const checksum = await this.generateChecksum(clipPath);

    // 7. Create File record with REPLAY_CLIP resourceType
    // resourceId stays as userId for clip library ownership
    // Best-effort, like uploads: a failed probe stores null and never fails
    // the capture.
    const dimensions = await this.mediaDimensionsService.read(
      clipPath,
      'video/mp4',
    );
    const file = await this.databaseService.file.create({
      data: {
        filename: clipFilename,
        mimeType: 'video/mp4',
        fileType: 'VIDEO',
        size: stats.size,
        width: dimensions?.width ?? null,
        height: dimensions?.height ?? null,
        checksum,
        uploadedById: userId,
        storageType: 'LOCAL',
        storagePath: clipPath,
        resourceType: 'REPLAY_CLIP',
        fileUserId: userId, // Clip owner (doesn't change when shared)
      },
    });

    await this.storageQuotaService.incrementUserStorage(userId, stats.size);

    this.logger.log(`Created file record: ${file.id}`);

    // Generate thumbnail for the video clip before the message is created,
    // so the broadcast/cached message carries hasThumbnail: true.
    // Failure is non-fatal — the clip is still posted without a thumbnail.
    await this.generateThumbnail(clipPath, file.id);

    // 8. Create ReplayClip record
    const clip = await this.databaseService.replayClip.create({
      data: {
        userId,
        fileId: file.id,
        channelId,
        durationSeconds: actualDurationSeconds,
        name,
      },
    });

    this.logger.log(
      `Successfully created replay clip ${clip.id} (${stats.size} bytes, ${actualDurationSeconds}s)`,
    );

    // 9. Optionally create message with clip attachment (for channel/dm destinations)
    let messageId: string | undefined;
    let notPosted: string | undefined;

    if (destination === 'channel' || destination === 'dm') {
      const sizeMB = Math.round(stats.size / 1024 / 1024);

      // Delegate message creation + broadcast to the messages module via a
      // domain event (avoids importing MessagesModule, which would create a
      // circular module dependency).
      const eventPayload: ClipMessageCreateEvent = {
        authorId: userId,
        fileId: file.id,
        durationSeconds: actualDurationSeconds,
        sizeMB,
        destination,
        targetChannelId,
        targetDirectMessageGroupId,
      };

      this.logger.log(`Requesting clip message for file: ${file.id}`);
      try {
        ({ messageId } = await emitClipMessageCreate(
          this.eventEmitter,
          eventPayload,
        ));
        this.logger.log(
          `Posted replay clip message ${messageId} to ${destination}`,
        );
      } catch (error) {
        // The clip is saved and counted: a failed post (slow mode, say)
        // must not report it as failed
        notPosted =
          error instanceof HttpException
            ? error.message
            : 'The message could not be sent.';
        this.logger.warn(
          `Clip ${clip.id} not posted to ${destination}: ${getErrorMessage(error)}`,
        );
      }
    } else {
      this.logger.log(
        `Clip saved to library only (destination: ${destination})`,
      );
    }

    // 10. Return response with download URL and optional message ID
    return {
      clip: {
        clipId: clip.id,
        fileId: file.id,
        durationSeconds: actualDurationSeconds,
        requestedDurationSeconds,
        sizeBytes: stats.size,
        downloadUrl: `/file/${file.id}`,
        messageId,
      },
      notPosted,
    };
  }

  // ===========================================================================
  // Replay recording (the replay recorder, see ReplayPassthroughService)
  // ===========================================================================

  private async startPassthroughBuffer(params: {
    userId: string;
    channelId: string;
    roomName: string;
    videoTrackId: string;
    audioTrackId?: string;
    videoCodec?: string;
  }) {
    let session: EgressSession;
    try {
      session = await this.passthrough.start(params);
    } catch (error) {
      if (error instanceof HttpException) throw error;
      this.logger.error(
        `Failed to start passthrough recording for user ${params.userId}: ${getErrorMessage(error)}`,
      );
      throw new BadRequestException(
        'Could not start the replay recorder. Please try screen sharing again.',
      );
    }
    // The recorder's first chunk lands around 30 s: the fallback check retries
    // until it does, and the chunk event itself notifies sooner (see
    // ReplayRecorderEventsService).
    this.scheduleSegmentCheck(session.id, params.userId, params.channelId);
    return {
      sessionId: session.id,
      egressId: session.egressId,
      status: session.status,
    };
  }

  /**
   * Stop a passthrough session: mark it stopped first (so the recorder
   * reconcile doesn't take it for a lost recording), stop the recorder, then
   * delete its files.
   */
  private async stopPassthroughBuffer(userId: string, session: EgressSession) {
    const { count } = await this.databaseService.egressSession.updateMany({
      where: { id: session.id, status: 'active' },
      data: { status: 'stopped_by_user', endedAt: new Date() },
    });
    if (count === 0) {
      // Ended meanwhile (the share ended, the recorder gave up): that path
      // stops the recorder and deletes the files
      return {
        sessionId: session.id,
        egressId: session.egressId,
        status: 'stopped',
      };
    }
    await this.passthrough.stopRecording(session.id);
    await this.deleteChunkRows(session.id);
    try {
      await this.storageService.deleteSegmentDirectory(session.segmentPath, {
        recursive: true,
        force: true,
      });
    } catch (cleanupError) {
      this.logger.warn(
        `Failed to cleanup recording ${session.id}: ${getErrorMessage(cleanupError)}`,
      );
    }
    this.logger.log(
      `Passthrough session ${session.id} stopped for user ${userId}`,
    );
    return {
      sessionId: session.id,
      egressId: session.egressId,
      status: 'stopped',
    };
  }

  /**
   * An ended session's chunk rows describe files that are going. Best-effort:
   * the replay cron deletes any that are left.
   */
  private async deleteChunkRows(sessionId: string): Promise<void> {
    try {
      await this.databaseService.replayChunk.deleteMany({
        where: { sessionId },
      });
    } catch (error) {
      this.logger.warn(
        `Failed to delete the chunk rows of ${sessionId}: ${getErrorMessage(error)}`,
      );
    }
  }

  /** The caller's active session, or 404. */
  private async activeSessionForCapture(
    userId: string,
  ): Promise<EgressSession> {
    const session = await this.requireActiveSession(userId);
    await this.assertMayCapture(userId, session.channelId);
    return session;
  }

  /** Preview: snapshot the buffer into one MP4. */
  async createPreviewSnapshot(
    userId: string,
  ): Promise<ReplaySnapshotResponseDto> {
    const session = await this.activeSessionForCapture(userId);
    const snapshot = await this.passthrough.withSnapshotLock(userId, () =>
      this.passthrough.createSnapshot(userId, session),
    );
    return {
      snapshotId: snapshot.snapshotId,
      durationSeconds: snapshot.plan.durationSeconds,
      bufferStartTime: new Date(snapshot.startWallMs),
    };
  }

  /**
   * One of the caller's preview snapshots (MP4). Its files stay until
   * `release`, to be called once it has been sent.
   */
  async getPreviewSnapshot(
    userId: string,
    snapshotId: string,
  ): Promise<PreviewFile & { release: () => Promise<void> }> {
    const { snapshot, release } = await this.passthrough.readSnapshot(
      userId,
      snapshotId,
    );
    return {
      snapshotId,
      dir: snapshot.dir,
      // Absent for a snapshot from before an upgrade: answered as expired
      size: snapshot.previewSize,
      contentType: SNAPSHOT_PREVIEW.contentType,
      release,
    };
  }

  /**
   * Queue a passthrough clip and return its job id (replay/capture-async);
   * replayClipReady or replayClipFailed follows on the user's socket.
   */
  async captureReplayAsync(
    userId: string,
    dto: CaptureReplayDto,
  ): Promise<{ jobId: string }> {
    const session = await this.activeSessionForCapture(userId);
    await this.assertMayPostToDestination(userId, dto);
    if (!(await this.storageQuotaService.fitsQuota(userId, 0))) {
      throw this.quotaExceeded();
    }
    const jobId = await this.enqueuePassthroughClip(userId, session, dto);
    return { jobId };
  }

  private async enqueuePassthroughClip(
    userId: string,
    session: EgressSession,
    dto: CaptureReplayDto,
  ): Promise<string> {
    // Before the snapshot, by the share's codec when known; the snapshot's
    // own codec check follows (it is what decides the clip).
    assertH264Codec(session.videoCodec);
    const snapshot = await this.snapshotToCut(userId, session, dto.snapshotId);
    const isCustomRange =
      dto.startSeconds !== undefined && dto.endSeconds !== undefined;
    const range = this.passthrough.resolveRange(snapshot, dto);
    return this.passthrough.enqueueClip({
      snapshot,
      range,
      finalize: {
        userId,
        sessionId: session.id,
        channelId: session.channelId,
        destination: dto.destination,
        targetChannelId: dto.targetChannelId,
        targetDirectMessageGroupId: dto.targetDirectMessageGroupId,
        name: dto.name,
        requestedDurationSeconds: isCustomRange
          ? dto.endSeconds! - dto.startSeconds!
          : (dto.durationMinutes || 1) * 60,
        estimatedDurationSeconds: Math.round(
          range.endSeconds - range.startSeconds,
        ),
      },
    });
  }

  /**
   * replay/stream: the requested preset or range, copied here and now.
   */
  private async streamPassthroughReplay(
    userId: string,
    session: EgressSession,
    request: StreamReplayDto,
  ): Promise<string> {
    assertH264Codec(session.videoCodec);
    const snapshot = await this.snapshotToCut(
      userId,
      session,
      request.snapshotId,
    );
    try {
      const range = this.passthrough.resolveRange(snapshot, request);
      return await this.passthrough
        .copyClipNow(snapshot, range)
        .catch((error: unknown) => {
          // Every copy slot stayed taken: busy, not broken
          if (error instanceof SlotWaitTimeoutError) {
            throw new ReplayBusyException();
          }
          throw new BadRequestException(
            `Could not make the replay: ${getErrorMessage(error)}`,
          );
        });
    } finally {
      // A preview stays for its owner; one taken here is done with
      if (!request.snapshotId) {
        await this.passthrough.discardSnapshot(snapshot);
      }
    }
  }

  /**
   * The snapshot a clip is cut from: the caller's preview when one is named
   * (it must be of this share), else the buffer as it is now.
   */
  private async snapshotToCut(
    userId: string,
    session: EgressSession,
    snapshotId: string | undefined,
  ) {
    if (!snapshotId) {
      return this.passthrough.createSnapshot(userId, session, {
        preview: false,
      });
    }
    const snapshot = await this.passthrough.getSnapshot(userId, snapshotId);
    if (snapshot.sessionId !== session.id) {
      throw new BadRequestException(
        'This replay preview belongs to an earlier screen share. Open the preview again.',
      );
    }
    return snapshot;
  }

  /**
   * Finalize of a clip (ReplayClipCopyProcessor): move its MP4 into the
   * clips directory and make it a clip.
   */
  async finalizePassthroughClip(
    data: ReplayClipFinalizeJobData,
    encodedPath: string,
  ): Promise<{ clip: CaptureReplayResponseDto; notPosted?: string }> {
    if (data.destination === 'download') {
      throw new Error('a download is not saved as a clip');
    }
    // The destination was checked when the clip was queued; the copy can
    // take a while, and a ban, a timeout or a permission change since then
    // applies. Refused: the clip is still saved, to the library only.
    let destination = data.destination;
    let notPosted: string | undefined;
    try {
      await this.assertMayPostToDestination(data.userId, data);
    } catch (error) {
      if (!(error instanceof HttpException)) throw error;
      destination = 'library';
      notPosted = error.message;
      this.logger.warn(
        `Clip for ${data.userId} not posted to ${data.destination}: ${error.message}`,
      );
    }
    const diskName = `replay-${Date.now()}`;
    const clipFilename = data.name
      ? clipFileName(data.name)
      : `${diskName}.mp4`;
    const userClipsDir = path.join(this.clipsPath, data.userId);
    // Two clips can finish in the same millisecond: the file on disk is unique
    const clipPath = path.join(userClipsDir, `${diskName}-${randomUUID()}.mp4`);
    await this.storageService.ensureDirectory(userClipsDir);
    try {
      await fsPromises.rename(encodedPath, clipPath);
    } catch (error) {
      // The replay volume and the clips directory are often different mounts
      if ((error as NodeJS.ErrnoException).code !== 'EXDEV') throw error;
      await fsPromises.copyFile(encodedPath, clipPath);
      await fsPromises.rm(encodedPath, { force: true });
    }
    const finalized = await this.finalizeClip({
      userId: data.userId,
      channelId: data.channelId,
      destination,
      targetChannelId: data.targetChannelId,
      targetDirectMessageGroupId: data.targetDirectMessageGroupId,
      clipPath,
      clipFilename,
      name: data.name,
      estimatedDurationSeconds: data.estimatedDurationSeconds,
      requestedDurationSeconds: data.requestedDurationSeconds,
    });
    return {
      clip: finalized.clip,
      notPosted: notPosted ?? finalized.notPosted,
    };
  }

  /**
   * Generate SHA-256 checksum for a file
   *
   * @param filePath - Path to the file
   * @returns Hex-encoded SHA-256 hash
   * @private
   */
  private async generateChecksum(filePath: string): Promise<string> {
    return new Promise((resolve, reject) => {
      const hash = createHash('sha256');
      const stream = this.storageService.createReadStream(filePath);

      stream.on('data', (chunk) => hash.update(chunk));
      stream.on('end', () => resolve(hash.digest('hex')));
      stream.on('error', reject);
    });
  }

  /**
   * Generate a thumbnail for a replay clip and persist its path.
   * Errors are logged but never propagate to the capture response.
   */
  private async generateThumbnail(
    filePath: string,
    fileId: string,
  ): Promise<void> {
    try {
      const thumbnailPath = await this.thumbnailService.generateVideoThumbnail(
        filePath,
        fileId,
      );
      if (thumbnailPath) {
        await this.databaseService.file.update({
          where: { id: fileId },
          data: { thumbnailPath },
        });
        this.logger.log(`Generated thumbnail for replay clip ${fileId}`);
      }
    } catch (error) {
      this.logger.error(
        `Failed to generate thumbnail for replay clip ${fileId}: ${getErrorMessage(error)}`,
      );
    }
  }

  /**
   * Get session info for the user's active replay buffer.
   */
  async getSessionInfo(userId: string): Promise<{
    hasActiveSession: boolean;
    sessionId?: string;
    totalSegments?: number;
    totalDurationSeconds?: number;
    bufferStartTime?: Date;
    bufferEndTime?: Date;
  }> {
    const session = await this.databaseService.egressSession.findFirst({
      where: { userId, status: 'active' },
    });
    if (!session) return { hasActiveSession: false };

    const buffered = await this.passthrough.bufferedSeconds(session.id);
    return {
      hasActiveSession: true,
      sessionId: session.id,
      totalSegments: buffered.chunks,
      totalDurationSeconds: Math.floor(buffered.seconds),
      ...(buffered.startedAt
        ? { bufferStartTime: buffered.startedAt, bufferEndTime: new Date() }
        : {}),
    };
  }
}

// Clip library methods (getUserClips, getPublicClips, updateClip, deleteClip, shareClip)
// have been extracted to ClipLibraryService for better separation of concerns.
