import * as path from 'path';

/** Where versions before the fix saved clips when REPLAY_CLIPS_PATH was unset. */
export const LEGACY_REPLAY_CLIPS_PATH = '/app/uploads/replays';

export interface ReplayClipsPathConfig {
  REPLAY_CLIPS_PATH?: string;
  FILE_UPLOAD_DEST?: string;
}

/**
 * Where saved replay clips go, always as an absolute path.
 *
 * REPLAY_CLIPS_PATH when set; otherwise a "replays" folder inside
 * FILE_UPLOAD_DEST (which itself defaults to ./uploads).
 */
export function replayClipsPath(config: ReplayClipsPathConfig): string {
  return path.resolve(
    config.REPLAY_CLIPS_PATH ||
      path.join(config.FILE_UPLOAD_DEST || './uploads', 'replays'),
  );
}
