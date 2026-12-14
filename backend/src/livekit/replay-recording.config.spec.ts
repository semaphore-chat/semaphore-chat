import { replayChunkSeconds } from './replay-recording.config';

describe('replay recording config', () => {
  it('reads the chunk length with a default and bounds', () => {
    expect(replayChunkSeconds({})).toBe(30);
    expect(replayChunkSeconds({ REPLAY_CHUNK_SECONDS: '60' })).toBe(60);
    expect(() => replayChunkSeconds({ REPLAY_CHUNK_SECONDS: '5' })).toThrow(
      /REPLAY_CHUNK_SECONDS/,
    );
    expect(() => replayChunkSeconds({ REPLAY_CHUNK_SECONDS: '301' })).toThrow(
      /REPLAY_CHUNK_SECONDS/,
    );
  });
});
