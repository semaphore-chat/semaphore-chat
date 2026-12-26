/**
 * "Mike's replay includes voices" over the call bar (one person, two, a long name; on a phone it sits between the
 * pane and the dock), and the replay mark on a person under a voice room.
 */
import { Stack } from '../../kit';
import { CallBar } from '../../shell/lounge/pieces/call/CallBar';
import { ReplayNoticeView } from '../../shell/lounge/pieces/call/ReplayNotice';
import { VoiceRoomCard } from '../../shell/lounge/pieces/community/VoiceRoomCard';
import type { ModeName } from '../../theme/derive/derivePalette';
import { CallSlotFrame } from '../fixtures/CallSlotFrame';
import { fakeCallBarModel } from '../fixtures/callBarFixtures';
import { KitFrameStage } from '../fixtures/kitStory';

const noop = () => undefined;
const MIKE = [{ id: 'u-1', name: 'Mike' }];
const TWO = [...MIKE, { id: 'u-2', name: 'Ana' }];
const LONG = [{ id: 'u-3', name: 'Bartholomew Featherstonehaugh-Worthington the Third' }];

function Bar({ people, mode = 'dark' }: { people: typeof MIKE; mode?: ModeName }) {
  return (
    <CallSlotFrame mode={mode}>
      {() => (
        <Stack gap="sm">
          <ReplayNoticeView people={people} onSettings={noop} onDismiss={noop} />
          <CallBar model={fakeCallBarModel()} />
        </Stack>
      )}
    </CallSlotFrame>
  );
}

export const OnePerson = () => <Bar people={MIKE} />;
export const OnePersonLight = () => <Bar mode="light" people={MIKE} />;
export const TwoPeople = () => <Bar people={TWO} />;
export const LongName = () => <Bar people={LONG} />;

/** Under a voice room: the mark beside someone whose replay includes voices. */
export const RoomCardMark = () => (
  <KitFrameStage mode="dark">
    <div style={{ width: 288, padding: 8 }}>
      <VoiceRoomCard
        name="Squad Up"
        people={[
          { id: 'me', name: 'you', recordsVoices: true },
          { id: 'u-1', name: 'Mike', recordsVoices: true, muted: true, deafened: true },
          { id: 'u-3', name: LONG[0].name, recordsVoices: true, streaming: true },
          { id: 'u-2', name: 'Ana' },
        ]}
        youId="me"
        speaking={new Set()}
        youAreHere
        open={false}
        canJoin
        joining={false}
        onJoin={noop}
        onOpen={noop}
        onPersonActions={noop}
      />
    </div>
  </KitFrameStage>
);
