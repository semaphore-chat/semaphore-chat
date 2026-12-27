/**
 * A sound played on this device only, outside any call: the same audio path as the soundboard's (`SoundEventPlayer`:
 * the soundboard volume and the chosen speaker), with a player of its own so that a call is left as it is.
 */
import { logger } from '../../utils/logger';
import { SoundEventPlayer } from './soundEventPlayer';
import { getSoundboardVolume } from './soundboardVolume';

const KEY = 'preview';

export interface SoundPreview {
  /** Stops it and closes its audio. `onEnd` is not called. */
  stop(): void;
}

/** Plays the file for at most `maxMs`; `onEnd` when it is over, was cut or could not play. */
export function previewSound(
  fileId: string,
  outputId: string | undefined,
  maxMs: number,
  onEnd: () => void,
): SoundPreview {
  const player = new SoundEventPlayer();
  player.setOutput(getSoundboardVolume(), false);
  player.setSink(outputId);
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    if (stopped) return;
    stopped = true;
    clearTimeout(timer);
    player.dispose();
  };
  const end = () => {
    if (stopped) return;
    stop();
    onEnd();
  };
  void (async () => {
    try {
      // First, while this is still the click: a browser may only start audio from one.
      const running = player.resume();
      const clip = await player.load(fileId);
      if (!(await running) || stopped) return end();
      player.start(KEY, clip, 1, end);
      timer = setTimeout(end, maxMs);
    } catch (error) {
      if (!stopped) logger.warn('[Soundboard] Could not preview the sound', error);
      end();
    }
  })();
  return { stop };
}
