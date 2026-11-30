/**
 * The soundboard of the voice channel you are in: the community's sounds, listed while the board is open, and
 * playing one to everyone in the call. The stage's room shows it, and the classic voice bar's button uses the same
 * list query and the same voice action, so the two cannot drift.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js), and no livekit-client values: the
 * voice connection hands over `playSoundboard`.
 */
import { useCallback, useMemo } from 'react';
import { useQuery } from '@tanstack/react-query';
import { soundboardControllerListCommunitySoundsOptions } from '../api-client/@tanstack/react-query.gen';
import type { CallBarModel } from './callBar';
import type { VoiceState } from '../contexts/VoiceContext';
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
  play(fileId: string): void;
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
        emoji: sound.emoji ?? null,
      })),
    [data],
  );

  const status: SoundboardStatus =
    !open || communityId === null ? 'idle' : isError ? 'error' : isPending ? 'loading' : 'ready';

  const playSoundboard = actions.playSoundboard;
  const play = useCallback(
    (fileId: string) => {
      // `playSoundboard` resolves once the clip is playing; a rejected fetch is the board's to report, not a
      // press's unhandled rejection.
      void Promise.resolve(playSoundboard(fileId)).catch((error: unknown) => {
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
