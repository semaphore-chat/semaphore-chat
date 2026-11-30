/**
 * One person's audio volume for the Lounge's voice stage: the mic ("User
 * volume") or a share's audio ("Stream volume"), 0-200%.
 *
 * The storage and the live application are the classic app's
 * (`volumeStorage`), so the two shells always agree on the current value:
 * the same localStorage keys and 0-2.0 floats, and the same app-wide
 * `audioBoostManager` path for volumes above 100%. `useRemoteVolumeEffect`
 * re-applies a stored volume when a track is (re)subscribed, so writing the
 * stored value plus applying it live covers a track that arrives later.
 *
 * "Mute for me" is volume 0 that remembers what to restore, as classic's
 * menu and share control do; the value to restore is kept alongside (a mute
 * and a reload still restore it), while the current value stays under the
 * classic key.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js),
 * no livekit-client values (types only).
 */
import { useCallback, useContext, useSyncExternalStore } from 'react';
import { VoiceStateContext } from '../contexts/VoiceContext';
import { useOptionalRoom } from '../hooks/useRoom';
import { useParticipantTracks } from '../hooks/useParticipantTracks';
import { TRACK_SOURCE } from '../features/voice/livekitEvents';
import {
  applyParticipantVolume,
  getStoredRestorePercent,
  getStoredVolumePercent,
  setStoredVolumePercent,
  subscribeVolumeStorage,
  type ParticipantVolumeSource,
} from '../features/voice/volumeStorage';

export interface ParticipantVolume {
  /** 0-200. */
  percent: number;
  setPercent(percent: number): void;
  /** Volume is 0 ("mute for me"), not the person's own mute. */
  muted: boolean;
  toggleMuted(): void;
  /** They publish audio for this source (the share has audio; the mic is published). */
  hasTrack: boolean;
}

export function useParticipantVolume(
  identity: string,
  source: ParticipantVolumeSource,
): ParticipantVolume {
  const room = useOptionalRoom()?.room ?? null;
  const deafened = useContext(VoiceStateContext)?.isDeafened ?? false;
  const { participant } = useParticipantTracks(identity);
  const wanted = source === 'share' ? TRACK_SOURCE.ScreenShareAudio : TRACK_SOURCE.Microphone;

  // The stored current value and the value an unmute restores both come from
  // storage, shared by every control (the menu, the share's button, classic's
  // menus): a change anywhere re-reads them here. A changed identity or source
  // is a changed snapshot function, so the next render reads that person's.
  const percent = useSyncExternalStore(
    subscribeVolumeStorage,
    () => getStoredVolumePercent(identity, wanted) ?? 100,
  );
  const storedRestore = useSyncExternalStore(subscribeVolumeStorage, () =>
    getStoredRestorePercent(identity, source),
  );
  // A value written before the restore was stored beside the current one has
  // no `:last`: the current value above 0 is the best (and only) restore.
  const restore = storedRestore ?? (percent > 0 ? percent : 100);

  const setPercent = useCallback(
    (next: number) => {
      const clamped = Math.round(Math.min(Math.max(next, 0), 200));
      // Writes the current value and, above 0, the restore value.
      setStoredVolumePercent(identity, source, clamped);
      // Deafened audio is silenced by useDeafenEffect; the stored volume is
      // applied when it ends, so a change now must not unmute the room.
      if (!deafened) applyParticipantVolume(room, identity, source, clamped);
    },
    [deafened, identity, room, source],
  );

  const toggleMuted = useCallback(() => {
    setPercent(percent === 0 ? (restore > 0 ? restore : 100) : 0);
  }, [percent, restore, setPercent]);

  let hasTrack = false;
  if (participant) {
    participant.audioTrackPublications.forEach((publication) => {
      if (publication.source === wanted) hasTrack = true;
    });
  }

  return { percent, setPercent, muted: percent === 0, toggleMuted, hasTrack };
}
