/**
 * The voice user menu (`RoomUserMenuView` in its `RoomOverlay`) and the focused share's volume popover: another
 * person, yourself, a moderator, someone sharing with audio, the phone Sheet, and both light. The volume sliders
 * move in the story (their state is local), as in the room; the profile and server actions are inert.
 */
import { useState, type JSX } from 'react';
import { Button, Popover, Stack, Text } from '../../kit';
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
/** A moderator: Server mute below View profile. */
export const Moderator = () => <Menu options={{ canServerMute: true }} />;
/** They are already server-muted: Server unmute, and the mark beside their name. */
export const ServerMuted = () => <Menu options={{ canServerMute: true, serverMuted: true }} />;
/** You: only View profile. */
export const Yourself = () => <Menu options={{ isLocal: true }} />;
/** A deafened person keeps every option, with the mark beside the name. */
export const Deafened = () => <Menu options={{ deafened: true }} />;
/** The same menu, light. */
export const AnotherPersonLight = () => <Menu mode="light" />;

/** The focused share's Volume button opens this small popover. */
export const ShareVolumePopover = () => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const stream = useVolume(80);
  return (
    <KitStage>
      <Stack gap="sm">
        <Text tone="secondary">dropbear is sharing with audio.</Text>
        <div>
          <Button ref={(node) => setAnchor(node)}>Stream volume for dropbear</Button>
        </div>
      </Stack>
      <Popover open anchor={anchor} onClose={noop} label="Stream volume for dropbear" placement="bottom-start">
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
