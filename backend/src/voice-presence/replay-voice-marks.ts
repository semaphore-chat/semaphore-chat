import { Logger } from '@nestjs/common';
import type Redis from 'ioredis';
import { DatabaseService } from '@/database/database.service';

/** The two replay fields of a presence user, as sent to clients. */
export interface ReplayFlags {
  /** They allow their voice in replays and their app shows the notice. */
  voiceInReplays: boolean;
  /** Their app is keeping other people's voices for a replay now. */
  recordsVoices: boolean;
}

/** What is stored about one user of one call. */
export interface ReplayState {
  /** Their setting does not keep them out; false when it can't be read. */
  allowed: boolean;
  /** The session whose app said it shows the notice ('' when unknown). */
  noticeSid: string | null;
  recording: boolean;
  /** False when Redis could not be read: the other two are then guesses. */
  complete: boolean;
}

export function replayFlagsOf(
  state: ReplayState,
  { sid }: { sid?: string },
): ReplayFlags {
  const noticed = state.noticeSid !== null && (!sid || sid === state.noticeSid);
  return {
    voiceInReplays: state.allowed && noticed,
    recordsVoices: state.recording,
  };
}

const RECORDING_PREFIX = 'voice_replay_recording';
const NOTICE_PREFIX = 'voice_replay_notice';
const TOLD_PREFIX = 'voice_replay_told';
const TTL = 24 * 60 * 60;

/**
 * Forget a recording mark that a previous LiveKit session left. One without a
 * session is kept and becomes the joining session's: showing the notice too
 * long is the safe side. Returns 1 when it was removed.
 *
 * KEYS: recording
 * ARGV: the joining session id
 */
const FORGET_OLD_RECORDING_SCRIPT = `
local sid = redis.call('GET', KEYS[1])
if not sid or sid == ARGV[1] then return 0 end
if sid == '' then
  redis.call('SET', KEYS[1], ARGV[1], 'KEEPTTL')
  return 0
end
return redis.call('DEL', KEYS[1])
`;

/**
 * A leave forgets the recording mark only when it is the leaving session's.
 * One without a session may belong to a newer one, so it stays; it doesn't show
 * while the person isn't in the call.
 *
 * KEYS: recording
 * ARGV: the leaving session id, '' when unknown
 */
export const FORGET_LEFT_RECORDING_SCRIPT = `
local sid = redis.call('GET', KEYS[1])
if not sid or sid == '' or sid ~= ARGV[1] then return 0 end
return redis.call('DEL', KEYS[1])
`;

/**
 * The Redis keys behind the replay fields, one set per call and user, each
 * apart from the presence entry so that presence updates can't overwrite them:
 *
 * - recording: their app keeps voices; the value is the session that said so
 * - notice: their app shows the notice; the value is that session
 * - told: the fields last sent to the call, for the heartbeat to compare
 */
export class ReplayVoiceMarks {
  constructor(
    private readonly redis: Redis,
    private readonly databaseService: DatabaseService,
    private readonly logger: Logger,
  ) {}

  recordingKey(roomId: string, userId: string): string {
    return `${RECORDING_PREFIX}:${roomId}:${userId}`;
  }

  noticeKey(roomId: string, userId: string): string {
    return `${NOTICE_PREFIX}:${roomId}:${userId}`;
  }

  toldKey(roomId: string, userId: string): string {
    return `${TOLD_PREFIX}:${roomId}:${userId}`;
  }

  /**
   * The state of some users of one call. The setting is read from the database
   * each time, never copied, so it can't go stale.
   */
  async read(roomId: string, userIds: string[]): Promise<ReplayState[]> {
    if (userIds.length === 0) return [];
    let values: (string | null)[] = [];
    let complete = true;
    try {
      values = await this.redis.mget([
        ...userIds.map((id) => this.recordingKey(roomId, id)),
        ...userIds.map((id) => this.noticeKey(roomId, id)),
      ]);
    } catch (error) {
      complete = false;
      this.logger.error(
        `Could not read the replay marks of room ${roomId}`,
        error,
      );
    }
    const notices = userIds.map((_, i) => values?.[userIds.length + i] ?? null);
    const noticed = userIds.filter((_, i) => notices[i] !== null);
    let allowed = new Set<string>();
    if (noticed.length > 0) {
      try {
        const keptOut =
          await this.databaseService.userAppearanceSettings.findMany({
            where: { userId: { in: noticed }, keepVoiceOutOfReplays: true },
            select: { userId: true },
          });
        const out = new Set(keptOut.map((row) => row.userId));
        allowed = new Set(noticed.filter((id) => !out.has(id)));
      } catch (error) {
        this.logger.error(
          `Could not read the replay voice settings in room ${roomId}`,
          error,
        );
      }
    }
    return userIds.map((id, i) => ({
      allowed: allowed.has(id),
      noticeSid: notices[i],
      recording: typeof values?.[i] === 'string',
      complete,
    }));
  }

  /** What an app said about the notice; `undefined` leaves what is known. */
  async setNotice(
    roomId: string,
    userId: string,
    shows: boolean | undefined,
    sid: string | undefined,
  ): Promise<void> {
    if (shows === undefined) return;
    const key = this.noticeKey(roomId, userId);
    if (shows) {
      await this.redis.set(key, sid ?? '', 'EX', TTL);
    } else {
      await this.redis.del(key);
    }
  }

  async startRecording(
    roomId: string,
    userId: string,
    sid: string | undefined,
  ): Promise<void> {
    await this.redis.set(
      this.recordingKey(roomId, userId),
      sid ?? '',
      'EX',
      TTL,
    );
  }

  async stopRecording(roomId: string, userId: string): Promise<void> {
    await this.redis.del(this.recordingKey(roomId, userId));
  }

  /** Whether a mark left by an earlier LiveKit session was removed. */
  async forgetOldRecording(
    roomId: string,
    userId: string,
    sid: string | undefined,
  ): Promise<boolean> {
    if (!sid) return false;
    const removed = await this.redis.eval(
      FORGET_OLD_RECORDING_SCRIPT,
      1,
      this.recordingKey(roomId, userId),
      sid,
    );
    return removed === 1;
  }

  /** Keep the keys as long as the call goes on. */
  async refresh(roomId: string, userId: string): Promise<void> {
    await this.redis.expire(this.recordingKey(roomId, userId), TTL);
    await this.redis.expire(this.noticeKey(roomId, userId), TTL);
  }

  /** Best effort: without it the heartbeat only sends the fields once more. */
  async setTold(
    roomId: string,
    userId: string,
    flags: ReplayFlags,
  ): Promise<void> {
    try {
      await this.redis.set(
        this.toldKey(roomId, userId),
        encode(flags),
        'EX',
        TTL,
      );
    } catch (error) {
      this.logger.warn(
        `Could not note what room ${roomId} was told about ${userId}`,
        error,
      );
    }
  }

  async wasTold(
    roomId: string,
    userId: string,
    flags: ReplayFlags,
  ): Promise<boolean> {
    return (
      (await this.redis.get(this.toldKey(roomId, userId))) === encode(flags)
    );
  }
}

function encode({ voiceInReplays, recordsVoices }: ReplayFlags): string {
  return `${Number(voiceInReplays)}${Number(recordsVoices)}`;
}
