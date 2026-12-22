/**
 * The microphone level of the call you are in, for the stage's voice settings (C4 V2c): the published local mic
 * track, through an AnalyserNode, read as the same 0–100 voice-band level the classic settings meter shows
 * (`computeVoiceLevel`). Measuring the published track means the meter shows what the call is actually sending, and
 * the track only ever gets an analyser attached: nothing stops, replaces or re-captures it.
 *
 * Only while `active`: the AudioContext is closed, its node disconnected and the timer cleared on unmount, when
 * `active` turns false, and when the track changes (a device switch replaces the capture track). Headless and free of
 * livekit-client values (the room's event names and track sources are the string mirrors in
 * features/voice/livekitEvents).
 */
import { useEffect, useMemo, useState } from 'react';
import type { Participant, Track, TrackPublication } from 'livekit-client';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { ROOM_EVENT, TRACK_SOURCE } from '../features/voice/livekitEvents';
import { computeVoiceLevel } from '../utils/audioLevel';

/** How often the meter is sampled: often enough to move with speech, cheap enough for a panel. */
const SAMPLE_MS = 50;

/** The events that can give the mic publication a new track or take it away. */
const ROOM_EVENTS = [
  ROOM_EVENT.LocalTrackPublished,
  ROOM_EVENT.LocalTrackUnpublished,
  ROOM_EVENT.LocalTrackSubscribed,
] as const;
const MUTE_EVENTS = [ROOM_EVENT.TrackMuted, ROOM_EVENT.TrackUnmuted] as const;

/**
 * The call's microphone level, 0–100 (0 when there is no published mic, or while `active` is false).
 *
 * @param active the meter is on screen: no AudioContext is opened otherwise.
 */
export function useMicLevel(active: boolean): number {
  const { state } = useVoiceConnection();
  const room = state.isConnected ? state.room : null;
  const [level, setLevel] = useState(0);
  // A local publication changed in place (a device switch swaps the capture track): re-read it.
  const [version, setVersion] = useState(0);

  useEffect(() => {
    if (!room) return;
    const bump = () => setVersion((current) => current + 1);
    const bumpLocalMute = (_publication: TrackPublication, participant: Participant) => {
      if (participant === room.localParticipant) bump();
    };
    // A device switch restarts the capture track on the same publication and only emits this event.
    const bumpActiveDevice = (kind: MediaDeviceKind) => {
      if (kind === 'audioinput') bump();
    };
    for (const event of ROOM_EVENTS) room.on(event, bump);
    room.on(ROOM_EVENT.ActiveDeviceChanged, bumpActiveDevice);
    for (const event of MUTE_EVENTS) room.on(event, bumpLocalMute);
    return () => {
      for (const event of ROOM_EVENTS) room.off(event, bump);
      room.off(ROOM_EVENT.ActiveDeviceChanged, bumpActiveDevice);
      for (const event of MUTE_EVENTS) room.off(event, bumpLocalMute);
    };
  }, [room]);

  const track = useMemo<MediaStreamTrack | null>(() => {
    if (!room) return null;
    const publication = room.localParticipant.getTrackPublication(TRACK_SOURCE.Microphone as Track.Source);
    // Muted is not absent: the meter reads the same track's (near) silence rather than vanishing mid-call.
    return publication?.track?.mediaStreamTrack ?? null;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- version: the publication changed in place
  }, [room, version]);

  useEffect(() => {
    if (!active) {
      setLevel(0);
      return;
    }
    if (track === null) {
      setLevel(0);
      return;
    }
    const AudioContextCtor = globalThis.AudioContext;
    if (typeof AudioContextCtor !== 'function') return;
    const context = new AudioContextCtor();
    const analyser = context.createAnalyser();
    analyser.fftSize = 256;
    const source = context.createMediaStreamSource(new MediaStream([track]));
    source.connect(analyser);
    const data = new Uint8Array(analyser.frequencyBinCount);
    let attachedTrack: MediaStreamTrack | null = track;
    const timer = setInterval(() => {
      // LiveKit can swap the mic track in place without emitting one of the
      // events above. Re-read the publication on every sample and re-attach
      // (the effect cleanup closes the old nodes) when it changed.
      const publication = room?.localParticipant.getTrackPublication(TRACK_SOURCE.Microphone as Track.Source);
      const published = publication?.track?.mediaStreamTrack ?? null;
      if (published !== attachedTrack) {
        attachedTrack = published;
        setVersion((current) => current + 1);
        return;
      }
      setLevel(computeVoiceLevel(analyser, data));
    }, SAMPLE_MS);
    return () => {
      clearInterval(timer);
      source.disconnect();
      analyser.disconnect();
      context.close().catch(() => undefined);
      setLevel(0);
    };
  }, [active, track, room]);

  return level;
}
