/**
 * The Lounge's voice debug sheet (V2f), the classic Voice Debug Panel on the kit: one table for the room, one for
 * your microphone, one row per remote person (subscription, track, audio elements, volume, inbound stats, quality,
 * and Resubscribe mic), and the event log with Pause and Clear. Export downloads the diagnostics JSON.
 *
 * `RoomDebugSheetView` is the arrangement (stories feed it a fake snapshot); `RoomDebugSheet` reads the call through
 * `useVoiceDebug` while it is open. It is loaded lazily by the call slot (`ShellCall`), so it is its own chunk.
 */
import type { JSX } from 'react';
import {
  Button,
  Sheet,
  Stack,
  Table,
  Text,
  type TableColumn,
  type TableRow,
} from '../../../../kit';
import { useVoiceDebug, type VoiceDebugRemote, type VoiceDebugSnapshot, type VoiceDebugHealthSeverity } from '../../../../data/voiceDebug';
import { closeVoiceDebugSheet, useVoiceDebugSheetOpen } from '../../../../data/voiceDebugSheet';

export interface RoomDebugSheetViewProps {
  open: boolean;
  snapshot: VoiceDebugSnapshot;
  onClose(): void;
  onExport(): void;
  onPause(): void;
  onClear(): void;
  onResubscribe(identity: string): void;
}

const ROOM_COLUMNS: TableColumn[] = [
  { id: 'field', header: 'Field' },
  { id: 'value', header: 'Value' },
];

const YOU_COLUMNS: TableColumn[] = [
  { id: 'field', header: 'Field' },
  { id: 'value', header: 'Value' },
];

const PEOPLE_COLUMNS: TableColumn[] = [
  { id: 'person', header: 'Person' },
  { id: 'mic', header: 'Mic' },
  { id: 'subscription', header: 'Subscription' },
  { id: 'track', header: 'Track' },
  { id: 'muted', header: 'Muted' },
  { id: 'audio', header: 'Audio elements' },
  { id: 'volume', header: 'Volume' },
  { id: 'bitrate', header: 'Bitrate' },
  { id: 'level', header: 'Level' },
  { id: 'energy', header: 'Energy' },
  { id: 'packets', header: 'Packets' },
  { id: 'jitter', header: 'Jitter' },
  { id: 'rtt', header: 'RTT' },
  { id: 'quality', header: 'Quality' },
  { id: 'health', header: 'Health' },
  { id: 'action', header: 'Action' },
];

const LOG_COLUMNS: TableColumn[] = [
  { id: 'time', header: 'Time' },
  { id: 'category', header: 'Category' },
  { id: 'event', header: 'Event' },
];

function yesNo(value: boolean | null): string {
  return value === null ? '—' : value ? 'Yes' : 'No';
}

function fixed(value: number | null, digits: number): string {
  return value === null ? '—' : value.toFixed(digits);
}

function formatTime(timestamp: number): string {
  const date = new Date(timestamp);
  const hh = String(date.getHours()).padStart(2, '0');
  const mm = String(date.getMinutes()).padStart(2, '0');
  const ss = String(date.getSeconds()).padStart(2, '0');
  const ms = String(date.getMilliseconds()).padStart(3, '0');
  return `${hh}:${mm}:${ss}.${ms}`;
}

const HEALTH_TONE: Record<VoiceDebugHealthSeverity, 'default' | 'accent' | 'danger'> = {
  ok: 'default',
  warn: 'accent',
  error: 'danger',
};

function peopleRows(remotes: VoiceDebugRemote[], onResubscribe: (identity: string) => void): TableRow[] {
  return remotes.map((remote) => ({
    id: remote.identity,
    cells: {
      person: (
        <Stack gap="xs">
          <Text variant="bodyStrong">{remote.name}</Text>
          <Text variant="small" tone="secondary">
            {remote.identity}
          </Text>
        </Stack>
      ),
      mic: remote.micPublished ? 'Published' : 'No mic',
      subscription: remote.subscription ?? '—',
      track: yesNo(remote.micPublished ? remote.hasTrack : null),
      muted: yesNo(remote.muted),
      audio: remote.micPublished ? String(remote.attachedElements) : '—',
      volume: fixed(remote.volume, 2),
      bitrate: remote.bitrateKbps === null ? '—' : `${Math.round(remote.bitrateKbps)} kbps`,
      level: fixed(remote.audioLevel, 3),
      energy: fixed(remote.energy, 2),
      packets: (
        <span data-testid={`voice-debug-packets-${remote.identity}`}>
          {`${remote.packetsReceived ?? '—'} received, ${remote.packetsLost} lost`}
        </span>
      ),
      jitter: remote.jitterMs === null ? '—' : `${remote.jitterMs} ms`,
      rtt: remote.rttMs === null ? '—' : `${remote.rttMs} ms`,
      quality: remote.quality,
      health: (
        <Text variant="small" tone={HEALTH_TONE[remote.health.severity]}>
          {remote.health.label}
        </Text>
      ),
      action: (
        <Button
          variant="ghost"
          size="sm"
          aria-label={`Resubscribe mic, ${remote.name}`}
          disabled={!remote.micPublished}
          onClick={() => onResubscribe(remote.identity)}
        >
          Resubscribe mic
        </Button>
      ),
    },
  }));
}

function logRows(snapshot: VoiceDebugSnapshot): TableRow[] {
  return [...snapshot.events].reverse().map((event) => ({
    id: String(event.id),
    cells: {
      time: formatTime(event.timestamp),
      category: event.category,
      event: event.message,
    },
  }));
}

export function RoomDebugSheetView({
  open,
  snapshot,
  onClose,
  onExport,
  onPause,
  onClear,
  onResubscribe,
}: RoomDebugSheetViewProps): JSX.Element {
  const room = snapshot.room;
  const roomRows: TableRow[] =
    room === null
      ? []
      : [
          { id: 'state', cells: { field: 'State', value: room.state } },
          { id: 'participants', cells: { field: 'Participants', value: String(room.participants) } },
          { id: 'quality', cells: { field: 'Your quality', value: room.quality } },
        ];
  const youRows: TableRow[] = [
    {
      id: 'publication',
      cells: {
        field: 'Mic publication',
        value: snapshot.mic.published ? (snapshot.mic.muted ? 'Muted' : 'Live') : 'No mic publication',
      },
    },
    { id: 'track', cells: { field: 'Track', value: snapshot.mic.hasTrack ? 'Active' : 'None' } },
    { id: 'speaking', cells: { field: 'Speaking', value: yesNo(snapshot.mic.speaking) } },
    { id: 'level', cells: { field: 'Level', value: `${snapshot.mic.level}%` } },
  ];

  return (
    <Sheet
      open={open}
      onClose={() => onClose()}
      title="Voice debug"
      size="lg"
      actions={
        <Button variant="primary" size="sm" onClick={onExport}>
          Export
        </Button>
      }
    >
      <Stack gap="lg">
        <Stack gap="sm">
          <Text variant="section" as="h3">
            Room
          </Text>
          <Table label="Room" columns={ROOM_COLUMNS} rows={roomRows} empty="Not in a room" />
        </Stack>

        <Stack gap="sm">
          <Text variant="section" as="h3">
            You
          </Text>
          <Table label="You" columns={YOU_COLUMNS} rows={youRows} />
        </Stack>

        <Stack gap="sm">
          <Text variant="section" as="h3">
            {`People (${snapshot.remotes.length})`}
          </Text>
          <Table
            label="People"
            columns={PEOPLE_COLUMNS}
            rows={peopleRows(snapshot.remotes, onResubscribe)}
            empty="No other participants in the room."
          />
        </Stack>

        <Stack gap="sm">
          <Stack gap="xs" direction="row" wrap>
            <Button variant="ghost" size="sm" onClick={onPause}>
              {snapshot.paused ? 'Resume' : 'Pause'}
            </Button>
            <Button variant="ghost" size="sm" onClick={onClear}>
              Clear
            </Button>
          </Stack>
          <Text variant="section" as="h3">
            {`Event log (${snapshot.events.length})`}
          </Text>
          <Table
            label="Event log"
            columns={LOG_COLUMNS}
            rows={logRows(snapshot)}
            empty="No events yet — connection events will appear here."
          />
        </Stack>
      </Stack>
    </Sheet>
  );
}

/** The sheet the call slot mounts on demand: reads the live snapshot while it is open. */
export function RoomDebugSheet(): JSX.Element {
  const open = useVoiceDebugSheetOpen();
  const debug = useVoiceDebug(open);
  return (
    <RoomDebugSheetView
      open={open}
      snapshot={debug.snapshot}
      onClose={closeVoiceDebugSheet}
      onExport={() => {
        void debug.exportDiagnostics();
      }}
      onPause={debug.togglePause}
      onClear={debug.clearLog}
      onResubscribe={debug.resubscribeMic}
    />
  );
}
