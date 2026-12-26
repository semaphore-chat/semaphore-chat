import { useEffect, useRef } from 'react';
import { Track, type LocalAudioTrack, type Room } from 'livekit-client';
import { getMicIntent, isCallMicMuted } from '../features/voice/callMic';
import { showNotice } from '../contexts/noticeChannel';
import { logger } from '../utils/logger';

export const MIC_RESTARTED_MESSAGE = 'Your microphone was interrupted while you were away. It is on again.';
export const MIC_RESTART_FAILED_MESSAGE =
  'Your microphone was interrupted. Mute and unmute to turn it back on.';
export const MIC_OFF_AFTER_RETURN_MESSAGE =
  'Your microphone turned off while you were away. Press the mic button to turn it back on.';

/** How long after the return before looking, so that LiveKit's own restart and late events are done. */
const SETTLE_MS = 1000;
/** A second look, when a restart of LiveKit's own is still under way. */
const SECOND_LOOK_MS = 4000;

interface Wishes {
  isDeafened: boolean;
  isServerMuted: boolean;
  isPushToTalk: boolean;
}

/** The mic as it was when the page was hidden, only if it was working then. */
interface Before {
  track: LocalAudioTrack;
  source: MediaStreamTrack;
  /** The system ended it since. LiveKit then restarts it itself, and mutes it if that fails. */
  ended: boolean;
  onEnded: () => void;
}

/**
 * A phone can end or mute the microphone while the app is in the background (a lock, another app, a phone call) and
 * leave it that way. On the way back, a microphone that was working when the app was left and is not now gets
 * restarted. One that is off or muted, by anyone, is left alone: nothing here turns a microphone on.
 */
export function useMicForegroundRecovery(room: Room | null, wishes: Wishes): void {
  const wishesRef = useRef(wishes);
  wishesRef.current = wishes;

  useEffect(() => {
    if (!room) return;
    let before: Before | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let gone = false;

    const publicationNow = () => room.localParticipant.getTrackPublication(Track.Source.Microphone);
    /** They, or a moderator, want it off, or it is only on while a key is held. */
    const wantedOff = () => {
      const { isDeafened, isServerMuted, isPushToTalk } = wishesRef.current;
      return isDeafened || isServerMuted || isPushToTalk || getMicIntent(room) === false;
    };

    const forget = () => {
      clearTimeout(timer);
      before?.source.removeEventListener('ended', before.onEnded);
      before = null;
    };

    const remember = () => {
      forget();
      const publication = publicationNow();
      const track = publication?.track as LocalAudioTrack | undefined;
      if (!publication || !track || publication.isMuted || isCallMicMuted() || wishesRef.current.isDeafened) return;
      const source = track.mediaStreamTrack;
      if (source.readyState !== 'live' || source.muted) return;
      const saved: Before = { track, source, ended: false, onEnded: () => (saved.ended = true) };
      source.addEventListener('ended', saved.onEnded);
      before = saved;
    };

    const stillInCall = (track: LocalAudioTrack) => !gone && publicationNow()?.track === track;

    const look = async (saved: Before, secondLook: boolean) => {
      if (document.visibilityState !== 'visible' || !stillInCall(saved.track)) return;
      if (publicationNow()!.isMuted) {
        forget();
        // Ended by the system and now muted, with nobody asking: LiveKit could not restart it.
        if (saved.ended && !wantedOff()) showNotice(MIC_OFF_AFTER_RETURN_MESSAGE, 'warning');
        return;
      }
      const source = saved.track.mediaStreamTrack;
      if (wantedOff() || isCallMicMuted() || (source.readyState === 'live' && !source.muted)) {
        forget();
        return;
      }
      if (saved.ended && !secondLook) {
        timer = setTimeout(() => void look(saved, true), SECOND_LOOK_MS);
        return;
      }
      forget();
      let failed = false;
      try {
        await saved.track.restartTrack();
      } catch (error) {
        logger.warn('[Voice] Could not restart the interrupted microphone:', error);
        failed = true;
      }
      // Muted, deafened or gone while the device was opening: say nothing and do not keep it open.
      if (!stillInCall(saved.track) || publicationNow()!.isMuted || isCallMicMuted() || wantedOff()) {
        saved.track.mediaStreamTrack.stop();
        return;
      }
      if (failed) showNotice(MIC_RESTART_FAILED_MESSAGE, 'warning');
      else showNotice(MIC_RESTARTED_MESSAGE, 'info');
    };

    const onReturn = () => {
      const saved = before;
      if (!saved || document.visibilityState !== 'visible') return;
      clearTimeout(timer);
      timer = setTimeout(() => void look(saved, false), SETTLE_MS);
    };
    const onVisibility = () => (document.visibilityState === 'hidden' ? remember() : onReturn());

    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('pageshow', onReturn);
    return () => {
      gone = true;
      forget();
      document.removeEventListener('visibilitychange', onVisibility);
      window.removeEventListener('pageshow', onReturn);
    };
  }, [room]);
}
