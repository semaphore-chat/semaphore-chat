/**
 * The soundboard of the voice channel you are in: the community's sounds, listed while the board is open, and
 * playing one to everyone in the call. The classic voice bar's button uses the same query options and the same
 * playSoundboard action, but its own component.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js), and no livekit-client values: the
 * voice connection hands over `playSoundboard`.
 */
import { useCallback, useMemo, useSyncExternalStore } from 'react';
import { useQuery } from '@tanstack/react-query';
import { soundboardControllerListCommunitySoundsOptions } from '../api-client/@tanstack/react-query.gen';
import type { CallBarModel } from './callBar';
import { useVoice, type VoiceState } from '../contexts/VoiceContext';
import { useVoicePublishPermissions } from '../hooks/useVoicePublishPermissions';
import { isSoundboardMuted, setSoundboardMuted, subscribeVolumeStorage } from '../features/voice/volumeStorage';
import { soundEvents } from '../features/voice/soundEventPlayer';
import type { SoundBadge } from '../features/voice/soundEvents';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { logger } from '../utils/logger';

export type SoundboardStatus = 'idle' | 'loading' | 'ready' | 'error';

export interface SoundboardSound {
  id: string;
  fileId: string;
  name: string;
  emoji: string | null;
}

export interface Soundboard {
  status: SoundboardStatus;
  sounds: SoundboardSound[];
  /** Plays a sound to everyone in the call. Failures are logged, never thrown. */
  play(sound: Pick<SoundboardSound, 'id' | 'fileId'>): void;
  retry(): void;
}

/** What the stage and the classic bar need to know: a call, as the call bar's model or the voice state. */
export type SoundboardCall = Pick<CallBarModel, 'place' | 'phase'> | Pick<VoiceState, 'isConnected' | 'communityId'>;

/**
 * Whether the soundboard is offered: a community channel call, as classic shows the button (`isConnected` and a
 * `communityId`). No RBAC check: the server decides what may be played, and the classic button does not ask either.
 */
export function soundboardAvailable(call: SoundboardCall | null | undefined): boolean {
  if (call === null || call === undefined) return false;
  if ('place' in call) {
    return call.phase !== 'connecting' && call.place.kind === 'channel' && call.place.communityId !== null;
  }
  return call.isConnected && call.communityId !== null;
}

/** The board's state beyond its list: why it is off, the cooldown, and your own playing sound. */
export interface SoundboardBoard {
  /** Why you can't play right now, or null. */
  blockedReason: string | null;
  /** The server said to wait. */
  coolingDown: boolean;
  /** Your sound that is playing, or null. */
  playingSoundId: string | null;
  stop(): void;
}

export function useSoundboardBoard(): SoundboardBoard {
  const { isDeafened, isServerMuted } = useVoice();
  const { canSpeak, speakBlockedReason } = useVoicePublishPermissions();
  const { actions } = useVoiceConnection();
  const { own, coolingDown } = useSyncExternalStore(soundEvents.subscribe, soundEvents.getSnapshot);
  const stopSoundboard = actions.stopSoundboard;
  const stop = useCallback(() => {
    void stopSoundboard();
  }, [stopSoundboard]);
  const blockedReason = isServerMuted
    ? "A moderator muted you, so you can't play sounds."
    : !canSpeak
      ? speakBlockedReason
      : isDeafened
        ? 'Undeafen to play sounds.'
        : null;
  return { blockedReason, coolingDown, playingSoundId: own?.soundId ?? null, stop };
}

/** The sound this person is playing, for their tile; undefined when none. */
export function useSoundBadge(userId: string): SoundBadge | undefined {
  return useSyncExternalStore(soundEvents.subscribe, () => soundEvents.getSnapshot().badges.get(userId));
}

/** "Mute soundboard" for one person, stored on this device; applies to a sound already playing. */
export function useSoundboardMute(userId: string): { muted: boolean; toggle(): void } {
  const muted = useSyncExternalStore(subscribeVolumeStorage, () => isSoundboardMuted(userId));
  const toggle = useCallback(() => setSoundboardMuted(userId, !isSoundboardMuted(userId)), [userId]);
  return { muted, toggle };
}

/**
 * The community's sounds, fetched only while `open` (as the classic popover does), and `play`.
 *
 * @param communityId the community of the call; null outside a community channel call.
 * @param open the board is on screen: the list is fetched then, and kept while it stays open.
 */
export function useSoundboard(communityId: string | null, open: boolean): Soundboard {
  const { actions } = useVoiceConnection();
  const query = useQuery({
    ...soundboardControllerListCommunitySoundsOptions({ path: { communityId: communityId ?? '' } }),
    enabled: open && communityId !== null,
  });
  const { data, isPending, isError, refetch } = query;

  const sounds = useMemo<SoundboardSound[]>(
    () =>
      (data ?? []).map((sound) => ({
        id: sound.id,
        fileId: sound.fileId,
        name: sound.name,
        emoji: sound.emoji?.trim() || null,
      })),
    [data],
  );

  const status: SoundboardStatus =
    !open || communityId === null ? 'idle' : isError ? 'error' : isPending ? 'loading' : 'ready';

  const playSoundboard = actions.playSoundboard;
  const play = useCallback(
    (sound: Pick<SoundboardSound, 'id' | 'fileId'>) => {
      // `playSoundboard` resolves once the clip is playing; a rejected fetch is the board's to report, not a
      // press's unhandled rejection.
      void Promise.resolve(playSoundboard({ id: sound.id, fileId: sound.fileId })).catch((error: unknown) => {
        logger.error('[Soundboard] Failed to play sound', error);
      });
    },
    [playSoundboard],
  );

  const retry = useCallback(() => {
    void refetch();
  }, [refetch]);

  return { status, sounds, play, retry };
}
