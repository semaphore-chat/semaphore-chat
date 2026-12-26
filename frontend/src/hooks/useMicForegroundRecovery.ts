import { useEffect } from 'react';
import { Track, type LocalAudioTrack, type Room } from 'livekit-client';
import { isCallMicMuted } from '../features/voice/callMic';
import { showNotice } from '../contexts/noticeChannel';
import { logger } from '../utils/logger';

export const MIC_RESTARTED_MESSAGE = 'Your microphone was interrupted while you were away. It is on again.';
export const MIC_RESTART_FAILED_MESSAGE =
  'Your microphone was interrupted. Mute and unmute to turn it back on.';

/**
 * A phone can end or mute the microphone while the app is in the background (a lock, another app, a phone call) and
 * leave it that way. On the way back, a microphone that should be live and is not gets restarted. One that is
 * off or muted in the app is left alone: nothing here turns a microphone on.
 */
export function useMicForegroundRecovery(room: Room | null, isDeafened: boolean): void {
  useEffect(() => {
    if (!room) return;
    let restarting = false;

    const recover = async () => {
      if (document.visibilityState !== 'visible' || restarting || isDeafened || isCallMicMuted()) return;
      const publication = room.localParticipant.getTrackPublication(Track.Source.Microphone);
      const track = publication?.track as LocalAudioTrack | undefined;
      if (!publication || !track || publication.isMuted) return;
      const source = track.mediaStreamTrack;
      if (source.readyState !== 'ended' && !source.muted) return;
      restarting = true;
      try {
        await track.restartTrack();
        showNotice(MIC_RESTARTED_MESSAGE, 'info');
      } catch (error) {
        logger.warn('[Voice] Could not restart the interrupted microphone:', error);
        showNotice(MIC_RESTART_FAILED_MESSAGE, 'warning');
      } finally {
        restarting = false;
      }
    };
    const onReturn = () => void recover();

    document.addEventListener('visibilitychange', onReturn);
    window.addEventListener('pageshow', onReturn);
    return () => {
      document.removeEventListener('visibilitychange', onReturn);
      window.removeEventListener('pageshow', onReturn);
    };
  }, [room, isDeafened]);
}
