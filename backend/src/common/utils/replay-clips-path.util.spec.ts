import * as path from 'path';
import {
  LEGACY_REPLAY_CLIPS_PATH,
  replayClipsPath,
} from './replay-clips-path.util';

describe('replayClipsPath', () => {
  it('uses REPLAY_CLIPS_PATH when set', () => {
    expect(
      replayClipsPath({
        REPLAY_CLIPS_PATH: '/data/clips',
        FILE_UPLOAD_DEST: '/data/uploads',
      }),
    ).toBe('/data/clips');
  });

  it('resolves a relative REPLAY_CLIPS_PATH against the working directory', () => {
    expect(replayClipsPath({ REPLAY_CLIPS_PATH: 'clips' })).toBe(
      path.resolve('clips'),
    );
  });

  it('puts clips in replays inside FILE_UPLOAD_DEST when only that is set', () => {
    expect(replayClipsPath({ FILE_UPLOAD_DEST: '/data/uploads' })).toBe(
      '/data/uploads/replays',
    );
  });

  it('resolves a relative FILE_UPLOAD_DEST against the working directory', () => {
    expect(replayClipsPath({ FILE_UPLOAD_DEST: './uploads' })).toBe(
      path.resolve('./uploads/replays'),
    );
  });

  it('defaults to replays inside ./uploads when neither is set', () => {
    expect(replayClipsPath({})).toBe(path.resolve('./uploads/replays'));
  });

  it('treats empty strings as not set', () => {
    expect(
      replayClipsPath({ REPLAY_CLIPS_PATH: '', FILE_UPLOAD_DEST: '' }),
    ).toBe(path.resolve('./uploads/replays'));
    expect(
      replayClipsPath({
        REPLAY_CLIPS_PATH: '',
        FILE_UPLOAD_DEST: '/data/uploads',
      }),
    ).toBe('/data/uploads/replays');
  });

  it('keeps the Helm chart and docker-compose.prod.yml default (/app/uploads/replays)', () => {
    // helm/semaphore-chat/templates/backend/configmap.yaml and
    // docker-compose.prod.yml both set FILE_UPLOAD_DEST=/app/uploads.
    expect(replayClipsPath({ FILE_UPLOAD_DEST: '/app/uploads' })).toBe(
      '/app/uploads/replays',
    );
  });

  it('names the legacy default folder', () => {
    expect(LEGACY_REPLAY_CLIPS_PATH).toBe('/app/uploads/replays');
  });
});
