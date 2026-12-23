/**
 * The voice user menu (`RoomUserMenuView` in its `RoomOverlay`) and the focused share's volume popover: another
 * person, yourself, a moderator, someone sharing with audio, the phone Sheet, and both light. The volume sliders
 * move in the story (their state is local), as in the room; the profile and server actions are inert.
 */
import { useState, type JSX } from 'react';
import { Button, ConfirmDialog, IconButton, Popover, Stack, Text } from '../../kit';
import { RoomShareVolumeView, RoomUserMenuView, type RoomUserMenuViewProps } from '../../shell/lounge/screens/room/RoomUserMenu';
import { RoomOverlay } from '../../shell/lounge/screens/room/RoomOverlay';
import type { ModeName } from '../../theme/derive/derivePalette';
import { KitStage } from '../fixtures/kitStory';

const noop = () => undefined;

function useVolume(initial = 100) {
  const [percent, setPercentValue] = useState(initial);
  const [previous, setPrevious] = useState(initial > 0 ? initial : 100);
  const [muted, setMuted] = useState(initial === 0);
  const setPercent = (next: number) => {
    setPercentValue(next);
    setMuted(next === 0);
    if (next > 0) setPrevious(next);
  };
  return {
    percent,
    muted,
    setPercent,
    toggleMuted: () => {
      setMuted(!muted);
      setPercentValue(muted ? previous : 0);
    },
  };
}

type MenuOptions = Partial<Omit<RoomUserMenuViewProps, 'name' | 'onViewProfile' | 'onToggleServerMute'>>;

function Menu({ mode = 'dark', options = {} }: { mode?: ModeName; options?: MenuOptions }): JSX.Element {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const volume = useVolume(100);
  return (
    <KitStage mode={mode}>
      <Button ref={(node) => setAnchor(node)}>Open the menu</Button>
      <RoomOverlay open anchor={anchor} title="Options for dropbear" onClose={noop}>
        <RoomUserMenuView
          soundboard={{ muted: false, toggle: noop }}
          name="dropbear"
          isLocal={false}
          serverMuted={false}
          canServerMute={false}
          volume={volume}
          onViewProfile={noop}
          onToggleServerMute={noop}
          {...options}
        />
      </RoomOverlay>
    </KitStage>
  );
}

/** Another person: Mute for me, User volume, View profile. */
export const AnotherPerson = () => <Menu />;
/** Someone sharing with audio: Stream volume under User volume. */
export function SharingWithAudio() {
  const stream = useVolume(80);
  return <Menu options={{ stream }} />;
}
/** A moderator: Server mute and Remove from call below View profile. */
export const Moderator = () => <Menu options={{ canServerMute: true, canRemove: true }} />;
/** They are already server-muted: Server unmute, and the mark beside their name. */
export const ServerMuted = () => <Menu options={{ canServerMute: true, canRemove: true, serverMuted: true }} />;
/** The server mute failed: the menu stays open and says so under the action. */
export const MuteFailed = () => <Menu options={{ canServerMute: true, canRemove: true, serverMuteFailed: true }} />;
/** You: only View profile. */
export const Yourself = () => <Menu options={{ isLocal: true }} />;
/** A deafened person keeps every option, with the mark beside the name. */
export const Deafened = () => <Menu options={{ deafened: true }} />;
/** "Mute soundboard" ticked for this person. */
export const SoundboardMuted = () => <Menu options={{ soundboard: { muted: true, toggle: noop } }} />;
export const AnotherPersonLight = () => <Menu mode="light" />;

const moderation = (['kick', 'timeout', 'ban'] as const).map((id) => ({
  id,
  label: id === 'kick' ? 'Kick' : id === 'timeout' ? 'Time out' : 'Ban',
  icon: id === 'kick' ? ('UserMinus' as const) : id === 'timeout' ? ('Timer' as const) : ('Ban' as const),
  tone: id === 'ban' ? ('danger' as const) : undefined,
  onSelect: noop,
}));

/** A moderator with every permission: Server mute, then Kick, Time out and Ban. */
export const FullModeration = () => <Menu options={{ canServerMute: true, canRemove: true, moderation }} />;

/** Someone who outranks you: no server mute, Remove from call or Kick. */
export const OutranksYou = () => <Menu options={{ moderation: [] }} />;

function RemoveConfirm({ phase, error = null }: { phase: 'confirming' | 'working' | 'failed'; error?: string | null }) {
  return (
    <KitStage>
      <ConfirmDialog
        phase={phase}
        error={error}
        title="Remove dropbear from the call?"
        description="They can join again."
        confirmLabel="Remove"
        onConfirm={noop}
        onCancel={noop}
        onPresence={noop}
      />
    </KitStage>
  );
}

/** "Remove from call" asks first. */
export const RemoveFromCallConfirm = () => <RemoveConfirm phase="confirming" />;
export const RemoveFromCallWorking = () => <RemoveConfirm phase="working" />;
/** The server refused: its words, in the dialog. */
export const RemoveFromCallRefused = () => (
  <RemoveConfirm phase="failed" error="You can only remove someone you outrank" />
);

/** Someone in a room you are not in, timed out already: no server mute, Remove timeout. */
export const ElsewhereTimedOut = () => (
  <Menu
    options={{ moderation: [moderation[0], { id: 'remove-timeout', label: 'Remove timeout', icon: 'TimerOff', onSelect: noop }, moderation[2]] }}
  />
);

/** What you may do is still being asked. */
export const ModerationLoading = () => (
  <Menu options={{ moderation: [{ id: 'moderation-status', label: 'Checking permissions…', disabled: true, onSelect: noop }] }} />
);

/** The focused share's volume button sits beside "Stop watching" and opens this small popover (as in the room). */
export const ShareVolumePopover = () => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const stream = useVolume(80);
  return (
    <KitStage>
      <Stack gap="sm">
        <Text tone="secondary">dropbear is sharing with audio.</Text>
        <Stack direction="row" gap="xs" wrap>
          <Button variant="soft" size="sm">
            Stop watching
          </Button>
          <IconButton
            ref={(node) => setAnchor(node)}
            icon="Volume2"
            label="Stream volume for dropbear"
            size="sm"
            variant="soft"
          />
        </Stack>
      </Stack>
      <Popover open anchor={anchor} onClose={noop} label="Stream volume for dropbear" placement="top-end">
        <RoomShareVolumeView
          percent={stream.percent}
          muted={stream.muted}
          onSetPercent={stream.setPercent}
          onToggleMuted={stream.toggleMuted}
        />
      </Popover>
    </KitStage>
  );
};

/** The phone Sheet (the overlay's own title and Close are the Sheet's). */
export const PhoneSheet = () => <Menu />;
PhoneSheet.meta = { viewports: ['phone'] };
