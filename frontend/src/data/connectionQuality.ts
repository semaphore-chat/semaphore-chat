/**
 * Your connection to the voice server, for the Lounge stage's header: the quality LiveKit reports for the local
 * participant (with "Reconnecting…" while the room reconnects), and the transport behind it — the ping and whether
 * the media goes direct or through TURN.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js). The room arrives through the voice
 * connection, its types are `livekit-client` types only, and its event names come from
 * `features/voice/livekitEvents`.
 */
import { useEffect, useState } from 'react';
import type { Participant } from 'livekit-client';
import { getIceSummary, type IceSummary } from '../features/voice/iceSummary';
import { describeConnectionQuality, type Quality, type QualityInfo } from '../features/voice/connectionQuality';
import {
  CONNECTION_QUALITY,
  CONNECTION_STATE,
  PARTICIPANT_EVENT,
  ROOM_EVENT,
} from '../features/voice/livekitEvents';
import { useVoiceConnection } from '../hooks/useVoiceConnection';

/** How close the selected ICE path is to the server: a direct pair, or one end of it a TURN relay. */
export type ConnectionRoute = 'Direct' | 'Relay';

export interface ConnectionStats {
  /** The selected candidate pair's round-trip time, rounded to whole milliseconds; null until known. */
  pingMs: number | null;
  /** Direct unless the selected pair's local or remote candidate is a relay; null until a pair is selected. */
  route: ConnectionRoute | null;
}

export const CONNECTION_STATS_UNKNOWN: ConnectionStats = { pingMs: null, route: null };

/** How often the open panel refreshes the transport stats. */
const POLL_MS = 2_000;

/** Pure: the ping and route shown for an ICE summary. Relay on either side means the media goes through TURN. */
export function describeConnectionStats(summary: IceSummary | null): ConnectionStats {
  const pair = summary?.publisher?.selected ?? summary?.subscriber?.selected ?? null;
  if (pair === null) return CONNECTION_STATS_UNKNOWN;
  const relay = pair.localType === 'relay' || pair.remoteType === 'relay';
  return { pingMs: pair.rttMs ?? null, route: relay ? 'Relay' : 'Direct' };
}

/**
 * The local participant's connection quality, plus whether the room is reconnecting. Starts from the room's own
 * state, so a flag from a previous room (or a missed `reconnected`) can't stick, and resets when the room swaps.
 */
export function useConnectionQuality(): QualityInfo {
  const { state } = useVoiceConnection();
  const room = state.room;
  const [quality, setQuality] = useState<string>(
    room?.localParticipant?.connectionQuality ?? CONNECTION_QUALITY.Unknown,
  );
  const [reconnecting, setReconnecting] = useState(room?.state === CONNECTION_STATE.Reconnecting);

  useEffect(() => {
    // Start from the new room's actual state, so a flag from the previous room can't stick.
    setReconnecting(room?.state === CONNECTION_STATE.Reconnecting);
    if (!room) {
      setQuality(CONNECTION_QUALITY.Unknown);
      return;
    }
    setQuality(room.localParticipant?.connectionQuality ?? CONNECTION_QUALITY.Unknown);
    const local = room.localParticipant;
    const onQuality = (next: Quality, participant?: Participant) => {
      if (!participant || participant === local) setQuality(next);
    };
    const onReconnecting = () => setReconnecting(true);
    const onReconnected = () => setReconnecting(false);
    room.on(ROOM_EVENT.ConnectionQualityChanged, onQuality);
    local?.on(PARTICIPANT_EVENT.ConnectionQualityChanged, onQuality);
    room.on(ROOM_EVENT.Reconnecting, onReconnecting);
    room.on(ROOM_EVENT.Reconnected, onReconnected);
    room.on(ROOM_EVENT.Disconnected, onReconnected);
    return () => {
      room.off(ROOM_EVENT.ConnectionQualityChanged, onQuality);
      local?.off(PARTICIPANT_EVENT.ConnectionQualityChanged, onQuality);
      room.off(ROOM_EVENT.Reconnecting, onReconnecting);
      room.off(ROOM_EVENT.Reconnected, onReconnected);
      room.off(ROOM_EVENT.Disconnected, onReconnected);
    };
  }, [room]);

  return describeConnectionQuality(quality, reconnecting);
}

/**
 * The call's transport details, read from LiveKit's peer connections while `open` (the panel that shows them is
 * on screen) and refreshed every two seconds. Closing the panel, or unmounting, stops the polling; the last values
 * stay until the next open's first read.
 */
export function useConnectionStats(open: boolean): ConnectionStats {
  const { state } = useVoiceConnection();
  const room = state.room;
  const [stats, setStats] = useState<ConnectionStats>(CONNECTION_STATS_UNKNOWN);

  useEffect(() => {
    if (!open || !room) return;
    let live = true;
    const poll = async () => {
      const next = describeConnectionStats(await getIceSummary(room));
      if (live) setStats(next);
    };
    void poll();
    const timer = setInterval(() => void poll(), POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [open, room]);

  return stats;
}
