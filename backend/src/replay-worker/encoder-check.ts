import type { ReplayEncoderSettings } from '../livekit/replay-recording.config';
import { encoderTestArgs } from '../livekit/replay-media';

type RunFfmpeg = (
  args: string[],
  options: { timeoutMs: number },
) => Promise<string>;

/**
 * Checks at worker start that the clip encoder works: this ffmpeg has it, and
 * a one-frame test encode with the configured device succeeds. Returns why
 * not, or null. A worker that can't encode must not start: it would
 * heartbeat, take clip jobs and fail every one.
 */
export async function checkEncoder(
  settings: ReplayEncoderSettings,
  run: RunFfmpeg,
): Promise<string | null> {
  const { encoder, device } = settings;
  const encoders = await run(['-hide_banner', '-encoders'], {
    timeoutMs: 15_000,
  });
  if (!new RegExp(`\\s${encoder}\\s`).test(encoders)) {
    return `REPLAY_ENCODER=${encoder}, but this ffmpeg has no such encoder`;
  }
  try {
    await run(encoderTestArgs(settings), { timeoutMs: 30_000 });
  } catch (error) {
    const reason = (error instanceof Error ? error.message : String(error))
      .split('\n')
      .slice(-5)
      .join(' ')
      .trim();
    const where =
      encoder === 'h264_vaapi' || encoder === 'h264_qsv'
        ? ` on ${device} (REPLAY_ENCODER_DEVICE)`
        : '';
    return (
      `REPLAY_ENCODER=${encoder}: a test encode${where} failed. ` +
      `A hardware encoder needs its device in the container and its driver ` +
      `and libraries in the image. ffmpeg said: ${reason}`
    );
  }
  return null;
}
