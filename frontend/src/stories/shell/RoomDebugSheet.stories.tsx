/**
 * The Lounge's voice debug sheet (`shell/lounge/screens/room/RoomDebugSheet`): the room, your microphone, one row
 * per remote person with their inbound audio numbers, and the event log. Four states: a call with two other people,
 * no microphone publication, an empty log, and a long log. Fed a fake snapshot, so no call is needed.
 */
import { useState, type JSX } from 'react';
import { RoomDebugSheetView } from '../../shell/lounge/screens/room/RoomDebugSheet';
import type { VoiceDebugRemote, VoiceDebugSnapshot } from '../../data/voiceDebug';
import type { VoiceEventEntry } from '../../hooks/useVoiceEventLogDef';
import { KitStage } from '../fixtures/kitStory';

const noop = () => undefined;

const START = Date.UTC(2026, 10, 30, 14, 32, 8);

const remote = (identity: string, name: string, extra: Partial<VoiceDebugRemote> = {}): VoiceDebugRemote => ({
  identity,
  name,
  quality: 'excellent',
  micPublished: true,
  subscription: 'subscribed',
  hasTrack: true,
  muted: false,
  speaking: false,
  attachedElements: 1,
  volume: 1,
  storedVolume: 1,
  bitrateKbps: 41.6,
  audioLevel: 0.084,
  energy: 128.42,
  packetsReceived: 18342,
  packetsLost: 0,
  jitterMs: 6,
  rttMs: 42,
  health: { severity: 'ok', label: 'Healthy' },
  ...extra,
});

const TWO_PEOPLE = [
  remote('u-drop', 'dropbear', { speaking: true, audioLevel: 0.211, energy: 402.19, packetsReceived: 21377 }),
  remote('u-pri', 'pri', {
    quality: 'poor',
    muted: true,
    attachedElements: 1,
    volume: 0,
    storedVolume: 0,
    bitrateKbps: null,
    audioLevel: 0,
    energy: 12.4,
    packetsReceived: 511,
    packetsLost: 7,
    jitterMs: 38,
    rttMs: 118,
    health: { severity: 'error', label: 'Track volume is 0 (deafened or muted-for-me)' },
  }),
];

const event = (id: number, category: VoiceEventEntry['category'], message: string): VoiceEventEntry => ({
  id,
  timestamp: START + id * 1_500,
  severity: category === 'quality' ? 'warn' : 'info',
  category,
  message,
});

const FEW_EVENTS = [
  event(1, 'participant', 'pri joined'),
  event(2, 'participant', 'dropbear joined'),
  event(3, 'connection', 'Room connected (sfu: voice.example.test)'),
];

const LONG_EVENTS = Array.from({ length: 80 }, (_, index) =>
  event(
    index,
    (['connection', 'participant', 'track', 'subscription', 'quality'] as const)[index % 5],
    [
      'Room reconnected',
      'dropbear published microphone (TR_abc123)',
      'Subscribed to pri microphone after 1 attempt',
      'Connection quality changed to poor',
      'Track subscription status changed: subscribed',
    ][index % 5] + ` — event ${index + 1}`,
  ),
);

const snapshot = (overrides: Partial<VoiceDebugSnapshot> = {}): VoiceDebugSnapshot => ({
  room: { state: 'connected', participants: 3, quality: 'excellent' },
  mic: { published: true, muted: false, hasTrack: true, speaking: false, level: 37 },
  remotes: TWO_PEOPLE,
  events: FEW_EVENTS,
  paused: false,
  ...overrides,
});

function Sheet({ state, mode = 'dark' }: { state: VoiceDebugSnapshot; mode?: 'dark' | 'light' }): JSX.Element {
  const [open, setOpen] = useState(true);
  return (
    <KitStage mode={mode}>
      <RoomDebugSheetView
        open={open}
        snapshot={state}
        onClose={() => setOpen(false)}
        onExport={noop}
        onPause={noop}
        onClear={noop}
        onResubscribe={noop}
      />
    </KitStage>
  );
}

/** A call with two other people: one healthy and speaking, one not subscribed and muted for you. */
export const Connected = () => <Sheet state={snapshot()} />;

/** No microphone publication: your row says so, and the person who joined muted has no mic either. */
export const NoMicPublication = () => (
  <Sheet
    state={snapshot({
      mic: { published: false, muted: false, hasTrack: false, speaking: false, level: 0 },
      remotes: [
        remote('u-drop', 'dropbear'),
        remote('u-pri', 'pri', {
          micPublished: false,
          subscription: null,
          hasTrack: false,
          muted: null,
          attachedElements: 0,
          volume: null,
          storedVolume: null,
          bitrateKbps: null,
          audioLevel: null,
          energy: null,
          packetsReceived: null,
          packetsLost: 0,
          jitterMs: null,
          rttMs: null,
          health: { severity: 'warn', label: 'No mic published — they may have joined muted' },
        }),
      ],
    })}
  />
);

/** Nothing has fired yet: the log's empty line, and the Pause button still there. */
export const EmptyLog = () => <Sheet state={snapshot({ events: [] })} />;

/** A long log: it scrolls inside the sheet, newest first, and Pause freezes it. */
export const LongLog = () => <Sheet state={snapshot({ events: LONG_EVENTS })} />;

/** Light theme. */
export const ConnectedLight = () => <Sheet state={snapshot()} mode="light" />;

/** A long, unbroken identity and a long name: they wrap inside the row instead of widening the sheet. */
export const LongIdentity = () => (
  <Sheet
    state={snapshot({
      remotes: [
        remote('u-0190a7c2-5d3e-7b1f-9a44-c0ffee1234567890-with-a-very-long-suffix', 'A person with a very long display name indeed', {
          packetsReceived: 123456789,
          bitrateKbps: 1234.56,
          energy: 98765.4321,
        }),
      ],
    })}
  />
);

/** Nobody else in the room, so the long log is on screen: it scrolls in its own box, with Pause and Clear above it. */
export const AloneLongLog = () => <Sheet state={snapshot({ remotes: [], events: LONG_EVENTS })} />;

/** The log paused: the button reads Resume. */
export const AlonePausedLight = () => (
  <Sheet state={snapshot({ remotes: [], events: LONG_EVENTS, paused: true })} mode="light" />
);
