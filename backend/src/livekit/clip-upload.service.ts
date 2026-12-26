import {
  ForbiddenException,
  HttpException,
  Injectable,
  Logger,
  NotFoundException,
  ServiceUnavailableException,
  UnprocessableEntityException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import {
  File,
  RbacActions,
  ReplayClip,
  ResourceType,
  StorageType,
} from '@prisma/client';
import { createHash, randomUUID } from 'crypto';
import { createWriteStream } from 'fs';
import { rm } from 'fs/promises';
import * as os from 'os';
import * as path from 'path';
import { pipeline } from 'stream/promises';
import { ErrorCode } from '@semaphore-chat/shared';
import { MEDIA_MAX_PIXELS } from '@/common/constants/media-limits.constant';
import { getErrorMessage } from '@/common/utils/error.utils';
import {
  releaseUnusedUploads,
  UNUSED_UPLOAD_AGE_MS,
} from '@/common/utils/file-release.utils';
import {
  mediaProcessSlots,
  SlotWaitTimeoutError,
} from '@/common/utils/process-slots.util';
import { DatabaseService } from '@/database/database.service';
import { ThumbnailService } from '@/file/thumbnail.service';
import { PermissionsService } from '@/roles/permissions.service';
import { StorageService } from '@/storage/storage.service';
import { ClipLibraryService } from './clip-library.service';
import { clipFileName } from './clip-name';
import { assertMayPostClip, postClipMessage } from './clip-posting';
import {
  RegisterClipDto,
  RegisterClipResponseDto,
} from './dto/register-clip.dto';
import { runFfmpeg } from './ffmpeg-exec';

/**
 * The most a clip's file may hold: the twenty minutes an app can keep, and room
 * for the keyframe before the chosen start.
 */
export const UPLOADED_CLIP_MAX_SECONDS = 1210;
const PROBE_TIMEOUT_MS = 30_000;
/** Twenty minutes of 100 frames a second, and its sound. */
const MAX_PACKETS = 200_000;
/** The slot is held while a file is fetched from storage, so that is limited. */
const COPY_TIMEOUT_MS = 120_000;
/** ffprobe failures that say nothing about the file. */
const NOT_THE_FILE =
  /Cannot allocate memory|Input\/output error|No such file or directory|Permission denied/;
const VIDEO_CODECS = ['h264'];
const AUDIO_CODECS = ['opus', 'aac'];

type CheckedFile = { seconds: number; thumbnailPath: string | null };

/** Clips an app made itself and uploaded, rather than the server capturing. */
@Injectable()
export class ClipUploadService {
  private readonly logger = new Logger(ClipUploadService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly storageService: StorageService,
    private readonly permissionsService: PermissionsService,
    private readonly thumbnailService: ThumbnailService,
    private readonly eventEmitter: EventEmitter2,
    private readonly clipLibraryService: ClipLibraryService,
  ) {}

  /**
   * Makes a clip of the caller's uploaded MP4 and posts it if asked. Asking
   * again for the same file gives the same clip and the same message.
   */
  async registerClip(
    userId: string,
    dto: RegisterClipDto,
  ): Promise<RegisterClipResponseDto> {
    // Someone else's file answers like a missing one
    const file = await this.databaseService.file.findFirst({
      where: {
        id: dto.fileId,
        uploadedById: userId,
        deletedAt: null,
        resourceType: ResourceType.REPLAY_CLIP,
      },
    });
    if (!file) throw uploadNotFound();

    const destination = dto.destination ?? 'library';
    let clip = await this.databaseService.replayClip.findFirst({
      where: { fileId: file.id },
    });
    if (!clip) {
      // Both before anything is made, so a refusal leaves no clip behind.
      // A repeat skips them: the message path checks what it posts.
      if (dto.channelId) {
        await this.assertMayCapture(userId, dto.channelId);
      }
      await this.assertMayPost(userId, { ...dto, destination });
      clip = await this.createClip(userId, file, dto);
    }

    const posted =
      destination === 'library' ? {} : await this.post(clip, file.size, dto);

    const saved = await this.databaseService.replayClip.findUnique({
      where: { id: clip.id },
      include: {
        file: {
          select: {
            id: true,
            filename: true,
            size: true,
            thumbnailPath: true,
          },
        },
      },
    });
    // Deleted while this ran
    if (!saved) throw uploadNotFound();

    return { ...this.clipLibraryService.toResponse(saved), ...posted };
  }

  /** As any clip's post is checked, with a code that says it was the place. */
  private async assertMayPost(
    userId: string,
    dto: Parameters<typeof assertMayPostClip>[3],
  ): Promise<void> {
    try {
      await assertMayPostClip(
        this.databaseService,
        this.permissionsService,
        userId,
        dto,
      );
    } catch (error) {
      if (!(error instanceof HttpException)) throw error;
      throw new HttpException(
        {
          statusCode: error.getStatus(),
          message: error.message,
          errorCode: ErrorCode.CLIP_DESTINATION_REFUSED,
        },
        error.getStatus(),
      );
    }
  }

  /**
   * The call may be over, so this asks whether the caller may capture in that
   * channel now.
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
    const channel = allowed
      ? await this.databaseService.channel.findUnique({
          where: { id: channelId },
          select: { type: true },
        })
      : null;
    if (channel?.type !== 'VOICE') {
      throw new ForbiddenException(
        "You don't have permission to capture replays in this channel",
      );
    }
  }

  private async createClip(
    userId: string,
    file: File,
    dto: RegisterClipDto,
  ): Promise<ReplayClip> {
    let checked: CheckedFile;
    try {
      checked = await this.checkFile(file, dto.hasVoices);
    } catch (error) {
      // Deleted or released while it was read: the file isn't at fault
      const live = await this.databaseService.file.findFirst({
        where: { id: file.id, deletedAt: null },
        select: { id: true },
      });
      if (!live) throw uploadNotFound();
      if (error instanceof BadClipFile) await this.releaseRefused(file.id);
      throw error;
    }
    const { seconds, thumbnailPath } = checked;

    return this.databaseService.$transaction(async (tx) => {
      // The user's row, then the file's, as where uploads are released: the
      // clean-up can't take the file from under the clip, and two requests
      // for one file make one clip
      await tx.$queryRaw`
          SELECT "id" FROM "User" WHERE "id" = ${userId} FOR NO KEY UPDATE`;
      await tx.$queryRaw`
          SELECT "id" FROM "File" WHERE "id" = ${file.id} FOR UPDATE`;
      const live = await tx.file.findFirst({
        where: { id: file.id, deletedAt: null },
        select: { id: true },
      });
      if (!live) throw uploadNotFound();
      const existing = await tx.replayClip.findFirst({
        where: { fileId: file.id },
      });
      if (existing) return existing;

      // A message that already carries the file keeps the name it shows
      await tx.file.updateMany({
        where: { id: file.id, messageAttachments: { none: {} } },
        data: {
          filename: dto.name
            ? clipFileName(dto.name)
            : `replay-${Date.now()}.mp4`,
        },
      });
      await tx.file.update({
        where: { id: file.id },
        data: {
          fileUserId: userId,
          ...(thumbnailPath && { thumbnailPath }),
        },
      });
      return tx.replayClip.create({
        data: {
          userId,
          fileId: file.id,
          channelId: dto.channelId ?? null,
          durationSeconds: seconds,
          name: dto.name,
          hasVoices: dto.hasVoices,
        },
      });
    });
  }

  /**
   * Checks the file and makes its picture if it has none. Clips are checked
   * one at a time, like other uploads, so at most one copy of a stored file
   * is on disk.
   */
  private async checkFile(
    file: File,
    hasVoices: boolean,
  ): Promise<CheckedFile> {
    try {
      return await mediaProcessSlots.run(async () => {
        const local = await this.localCopy(file);
        try {
          const seconds = await this.clipSeconds(
            local.path,
            file.mimeType,
            hasVoices,
          );
          // An upload normally has its picture already. Before the message,
          // so it carries hasThumbnail.
          const thumbnailPath = file.thumbnailPath
            ? null
            : await this.thumbnailService.generateVideoThumbnail(
                local.path,
                file.id,
                file.storageType,
                { inSlot: true },
              );
          return { seconds, thumbnailPath };
        } finally {
          await local.remove();
        }
      });
    } catch (error) {
      if (error instanceof SlotWaitTimeoutError) throw tryAgain();
      throw error;
    }
  }

  /**
   * A file that can never be a clip is released at once, with its storage,
   * unless something uses it.
   */
  private async releaseRefused(fileId: string): Promise<void> {
    // The age an unused upload must have doesn't apply here
    const cutoff = new Date(Date.now() + UNUSED_UPLOAD_AGE_MS);
    try {
      await this.databaseService.$transaction((tx) =>
        releaseUnusedUploads(tx, [fileId], cutoff),
      );
    } catch (error) {
      // The nightly clean-up gets it
      this.logger.warn(
        `Could not release a refused clip: ${getErrorMessage(error)}`,
      );
    }
  }

  /** The file on local disk, where ffmpeg can read it. */
  private async localCopy(
    file: File,
  ): Promise<{ path: string; remove: () => Promise<void> }> {
    if (file.storageType === StorageType.LOCAL) {
      return { path: file.storagePath, remove: async () => {} };
    }
    const scratch = path.join(os.tmpdir(), `clip-${file.id}-${randomUUID()}`);
    const remove = () => rm(scratch, { force: true });
    try {
      const provider = this.storageService.getProvider(file.storageType);
      await pipeline(
        await provider.getReadStream(file.storagePath),
        createWriteStream(scratch),
        { signal: AbortSignal.timeout(COPY_TIMEOUT_MS) },
      );
    } catch (error) {
      await remove();
      throw error;
    }
    return { path: scratch, remove };
  }

  /**
   * The clip's length in whole seconds, after checking with ffprobe that the
   * file is an MP4 with one H.264 video track and at most one sound track.
   * The limit is on everything in the file, from the first packet to the end of
   * the last: the movie header and edit lists aren't believed there. The length
   * returned is that less what an edit list hides at the front. Nothing is
   * decoded, so this doesn't promise that every frame is good.
   */
  private async clipSeconds(
    filePath: string,
    mimeType: string,
    hasVoices: boolean,
  ): Promise<number> {
    const { streams = [] } = JSON.parse(
      await this.probe(filePath, [
        '-show_entries',
        'stream=codec_type,codec_name',
        '-of',
        'json',
      ]),
    ) as { streams?: { codec_type?: string; codec_name?: string }[] };
    const video = streams.filter((s) => s.codec_type === 'video');
    const audio = streams.filter((s) => s.codec_type === 'audio');
    if (
      mimeType !== 'video/mp4' ||
      video.length !== 1 ||
      audio.length > 1 ||
      video.length + audio.length !== streams.length ||
      !VIDEO_CODECS.includes(video[0].codec_name ?? '') ||
      !audio.every((s) => AUDIO_CODECS.includes(s.codec_name ?? ''))
    ) {
      throw new BadClipFile(
        'A clip is an MP4 with one H.264 video track and at most one Opus or AAC sound track.',
      );
    }

    const seconds = packetSpan(
      await this.probe(filePath, [
        '-ignore_editlist',
        '1',
        // One more than the limit, to tell that there were more
        '-read_intervals',
        `%+#${MAX_PACKETS + 1}`,
        '-show_entries',
        'packet=pts_time,duration_time',
        '-of',
        'csv=p=0',
      ]),
    );
    if (!(seconds > 0)) {
      throw new BadClipFile('This video has no length.');
    }
    if (seconds > UPLOADED_CLIP_MAX_SECONDS) {
      throw new BadClipFile('A clip can be at most 20 minutes long.');
    }
    // What the request says, not the file: the upload stays
    if (hasVoices && audio.length === 0) {
      throw new UnprocessableEntityException(
        'A clip with voices needs a sound track.',
      );
    }
    return Math.max(1, Math.round(seconds - (await this.hidden(filePath))));
  }

  /**
   * The seconds of video an edit list hides at the front. With the list
   * applied, those packets have times before zero.
   */
  private async hidden(filePath: string): Promise<number> {
    const csv = await this.probe(filePath, [
      '-select_streams',
      'v:0',
      // The first few are enough: B-frames reorder no further
      '-read_intervals',
      '%+#32',
      '-show_entries',
      'packet=pts_time',
      '-of',
      'csv=p=0',
    ]);
    const times = csv.split('\n').map((line) => Number.parseFloat(line));
    return Math.max(0, -Math.min(0, ...times.filter(Number.isFinite)));
  }

  private async probe(filePath: string, show: string[]): Promise<string> {
    try {
      return await runFfmpeg(
        [
          '-v',
          'error',
          '-max_pixels',
          String(MEDIA_MAX_PIXELS),
          // Only ever read as an MP4, whatever the bytes look like
          '-f',
          'mp4',
          ...show,
          filePath,
        ],
        { timeoutMs: PROBE_TIMEOUT_MS, binary: 'ffprobe' },
      );
    } catch (error) {
      const message = getErrorMessage(error);
      this.logger.warn(`Could not read a clip: ${message}`);
      // Only ffprobe giving up on the file counts against it, not a time
      // limit or a kill
      if (/exited with \d+:/.test(message) && !NOT_THE_FILE.test(message)) {
        throw new BadClipFile('This file could not be read as an MP4 video.');
      }
      throw tryAgain();
    }
  }

  private async post(
    clip: ReplayClip,
    sizeBytes: number,
    dto: RegisterClipDto,
  ): Promise<{ messageId?: string; notPosted?: string }> {
    const destination = dto.destination as 'channel' | 'dm';
    const target =
      destination === 'channel'
        ? dto.targetChannelId!
        : dto.targetDirectMessageGroupId!;
    const clientNonce = clipPostNonce(clip.id, target);
    // Posted and then deleted: asking again must not bring it back
    const deleted = await this.databaseService.messageNonceTombstone.findUnique(
      {
        where: {
          authorId_clientNonce: { authorId: clip.userId, clientNonce },
        },
      },
    );
    if (deleted) return {};

    return postClipMessage(this.eventEmitter, this.logger, clip.id, {
      authorId: clip.userId,
      fileId: clip.fileId,
      durationSeconds: clip.durationSeconds,
      sizeMB: Math.round(sizeBytes / 1024 / 1024),
      destination,
      targetChannelId: dto.targetChannelId,
      targetDirectMessageGroupId: dto.targetDirectMessageGroupId,
      clientNonce,
    });
  }
}

/** The send id of a clip's post to one place: a UUID made from both. */
export function clipPostNonce(clipId: string, targetId: string): string {
  const hex = createHash('sha256')
    .update(`clip-post:${clipId}:${targetId}`)
    .digest('hex');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-5${hex.slice(13, 16)}-8${hex.slice(17, 20)}-${hex.slice(20, 32)}`;
}

function uploadNotFound() {
  return new NotFoundException('That upload could not be found.', {
    description: 'Not Found',
    errorCode: ErrorCode.CLIP_UPLOAD_NOT_FOUND,
  });
}

/** The file itself can't be a clip, whatever the request says. */
class BadClipFile extends UnprocessableEntityException {}

function tryAgain() {
  return new ServiceUnavailableException(
    'The server is busy. Try again in a moment.',
  );
}

/** Seconds from the first packet's start to the last one's end. */
function packetSpan(csv: string): number {
  let count = 0;
  let start = Infinity;
  let end = -Infinity;
  for (const line of csv.split('\n')) {
    const [pts, duration] = line.split(',');
    const at = Number.parseFloat(pts);
    if (!Number.isFinite(at)) continue;
    count++;
    start = Math.min(start, at);
    end = Math.max(end, at + (Number.parseFloat(duration) || 0));
  }
  if (count > MAX_PACKETS) {
    throw new BadClipFile('This video has too many frames for a clip.');
  }
  return end - start;
}
