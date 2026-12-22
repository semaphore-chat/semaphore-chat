/**
 * The voice room's header connection control: the kit SignalBars for your connection to the voice server, named
 * "Connection: Good", and the panel it opens — the quality, the ping in milliseconds and whether the media goes
 * direct or through TURN. The panel leaves room for V2f's "Open debug panel" button.
 *
 * `RoomConnectionView` is the arrangement (stories and tests feed it a quality and stats); `RoomConnection` reads
 * them from the call. The panel is the room's overlay: a Popover, or the kit Sheet on a phone or a touch-first
 * layout.
 */
import { useState, type JSX } from 'react';
import { Button, SignalBars, Stack, Text } from '../../../../kit';
import type { QualityInfo } from '../../../../features/voice/connectionQuality';
import { useConnectionQuality, useConnectionStats, type ConnectionStats } from '../../../../data/connectionQuality';
import { openVoiceDebugSheet } from '../../../../data/voiceDebugSheet';
import { RoomOverlay } from './RoomOverlay';

export interface RoomConnectionViewProps {
  info: QualityInfo;
  stats: ConnectionStats;
  open: boolean;
  /** The control the panel opens from; focus returns to it when it closes. */
  anchor: HTMLElement | null;
  onOpen(anchor: HTMLElement): void;
  onClose(): void;
  /** The panel's "Open debug panel": the call's debug sheet (V2f). Absent: no button (stories that only show the stats). */
  onOpenDebug?: () => void;
}

/** What the bars measure; the value is the quality in words ("Connection: Good"). */
const LABEL = 'Connection';

export function RoomConnectionView({
  info,
  stats,
  open,
  anchor,
  onOpen,
  onClose,
  onOpenDebug,
}: RoomConnectionViewProps): JSX.Element {
  return (
    // The large button is the 48 px touch target; its side padding is pulled back so the header keeps the room.
    <span
      data-testid="lounge-connection-quality"
      data-bars={info.bars}
      style={{ display: 'inline-flex', margin: '0 -8px' }}
    >
      <Button
        variant="ghost"
        size="lg"
        aria-label={`${LABEL}: ${info.label}`}
        tip={`${LABEL}: ${info.label}`}
        aria-expanded={open}
        aria-haspopup="dialog"
        onClick={(event) => onOpen(event.currentTarget)}
      >
        <SignalBars bars={info.bars} tone={info.tone} label={LABEL} valueText={info.label} />
      </Button>
      <RoomOverlay open={open} anchor={anchor} title="Connection" onClose={onClose}>
        <Stack gap="xs">
          <Text variant="bodyStrong">{`${LABEL}: ${info.label}`}</Text>
          <Text tone="secondary">{stats.pingMs === null ? 'Ping: —' : `Ping: ${stats.pingMs} ms`}</Text>
          <Text tone="secondary">{stats.route === null ? 'Route: —' : `Route: ${stats.route}`}</Text>
          {onOpenDebug !== undefined && (
            <Button variant="soft" size="sm" onClick={onOpenDebug}>
              Open debug panel
            </Button>
          )}
        </Stack>
      </RoomOverlay>
    </span>
  );
}

export function RoomConnection(): JSX.Element {
  const info = useConnectionQuality();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [open, setOpen] = useState(false);
  const stats = useConnectionStats(open);
  return (
    <RoomConnectionView
      info={info}
      stats={stats}
      open={open}
      anchor={anchor}
      onOpen={(element) => {
        setAnchor(element);
        setOpen(true);
      }}
      onClose={() => setOpen(false)}
      onOpenDebug={() => {
        setOpen(false);
        openVoiceDebugSheet();
      }}
    />
  );
}
