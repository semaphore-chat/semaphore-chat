/**
 * The stage's soundboard (`shell/lounge/screens/room/RoomSoundboard`): the kit's labelled PickerGrid — the sound's
 * emoji (or a speaker when it has none) over its name — and the LoadState faces it shares with the Lounge's other
 * screens: loading, empty, error with Try again, many sounds, long names, light. "Entrance sound" sits at the foot.
 */
import type { JSX } from 'react';
import { RoomSoundboardView } from '../../shell/lounge/screens/room/RoomSoundboard';
import type { SoundboardSound, SoundboardStatus } from '../../data/soundboard';
import { KitStage } from '../fixtures/kitStory';
import { ChatColumn } from '../kit/kitChatFixtures';
import type { ModeName } from '../../theme/derive/derivePalette';

const noop = () => undefined;

const EMOJI = ['📣', '😂', '🎺', '🎉', '🤖', '🐸', '🔥', '💀'];
const NAMES = ['Airhorn', 'Bruh', 'Sad trombone', 'Applause', 'Robot', 'Frog', 'Fire', 'Oof'];

const sound = (index: number, name = NAMES[index % NAMES.length]): SoundboardSound => ({
  id: `s-${index}`,
  fileId: `f-${index}`,
  name,
  emoji: index % 5 === 3 ? null : EMOJI[index % EMOJI.length],
});

const MANY = Array.from({ length: 24 }, (_, index) => sound(index));
const LONG = [
  sound(0, 'The extremely long airhorn sound from the Friday night co-op raid'),
  sound(1, 'Another one that goes on and on until the cell cuts it'),
  sound(2),
  sound(3, 'Short'),
];

function Board({
  mode = 'dark',
  status = 'ready',
  sounds = MANY,
  width = 400,
  blockedReason,
  coolingDown,
  playingSoundId,
}: {
  blockedReason?: string;
  coolingDown?: boolean;
  playingSoundId?: string;
  mode?: ModeName;
  status?: SoundboardStatus;
  sounds?: SoundboardSound[];
  width?: number;
}): JSX.Element {
  return (
    <KitStage mode={mode}>
      <ChatColumn width={width}>
        <RoomSoundboardView
          status={status}
          sounds={sounds}
          play={noop}
          retry={noop}
          stop={noop}
          blockedReason={blockedReason}
          coolingDown={coolingDown}
          playingSoundId={playingSoundId}
          onEntranceSound={noop}
        />
      </ChatColumn>
    </KitStage>
  );
}

/** The list is on its way. */
export const Loading = () => <Board status="loading" />;
/** No sounds yet: how an admin adds them. */
export const Empty = () => <Board status="ready" sounds={[]} />;
/** A community with a full board. */
export const Many = () => <Board />;
export const ManyLight = () => <Board mode="light" />;
/** Names longer than their cell: one line each, cut with an ellipsis; the name is whole to assistive technology. */
export const LongNames = () => <Board sounds={LONG} />;
/** The list failed: the error, with Try again. */
export const Error = () => <Board status="error" sounds={[]} />;
/** The error, light. */
export const ErrorLight = () => <Board mode="light" status="error" sounds={[]} />;
/** Your sound is playing: Stop under the grid. */
export const Playing = () => <Board playingSoundId="s-0" />;
export const PlayingLongNamePhone = () => <Board sounds={LONG} playingSoundId="s-0" width={320} />;
/** The server said to wait: the sounds are off for a moment. */
export const Cooldown = () => <Board coolingDown />;
export const Deafened = () => <Board blockedReason="Undeafen to play sounds." />;
export const ServerMuted = () => <Board blockedReason="A moderator muted you, so you can't play sounds." />;
export const ServerMutedPhoneLight = () => (
  <Board mode="light" width={320} blockedReason="A moderator muted you, so you can't play sounds." />
);
