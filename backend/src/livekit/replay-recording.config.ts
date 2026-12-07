/**
 * Replay buffer recording settings (environment variables).
 *
 * REPLAY_CHUNK_SECONDS (default 30): the recorder's chunk length. Each chunk
 * starts on a keyframe.
 */
type Env = Record<string, string | undefined>;

export function replayChunkSeconds(env: Env): number {
  const raw = env.REPLAY_CHUNK_SECONDS?.trim();
  if (!raw) return 30;
  const value = Number(raw);
  if (!Number.isInteger(value) || value < 10 || value > 300) {
    throw new Error(
      `REPLAY_CHUNK_SECONDS must be an integer from 10 to 300 (got "${raw}")`,
    );
  }
  return value;
}
