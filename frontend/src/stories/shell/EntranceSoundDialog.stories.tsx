/**
 * "Entrance sound" (`shell/lounge/pieces/community/EntranceSoundDialog`): the sound that plays when you join a voice
 * channel. Loading, the load failure, none picked and picked, long names, no sounds, no right, a deleted pick, a
 * failed save, a phone and light.
 */
import type { JSX } from 'react';
import { EntranceSoundDialogView, type EntranceSoundOption } from '../../shell/lounge/pieces/community/EntranceSoundDialog';
import type { EntranceState } from '../../data/entranceSound';
import { Button } from '../../kit';
import { KitStage } from '../fixtures/kitStory';
import type { ModeName } from '../../theme/derive/derivePalette';

const noop = () => undefined;

const SOUNDS: EntranceSoundOption[] = [
  { id: 's-1', name: 'Airhorn', emoji: '📣' },
  { id: 's-2', name: 'Sad trombone', emoji: '🎺' },
  { id: 's-3', name: 'Oof', emoji: null },
];
const LONG: EntranceSoundOption[] = [
  { id: 's-1', name: 'The extremely long airhorn sound from the Friday raid', emoji: '📣' },
  { id: 's-2', name: 'Anotherveryveryverylongnamewithoutasinglespaceinit', emoji: '🎺' },
];

function Stage({
  mode = 'dark',
  state = 'ready',
  sounds = SOUNDS,
  selected = null,
  community = 'Couch Co-op',
  saveFailed = false,
}: {
  mode?: ModeName;
  state?: EntranceState;
  sounds?: EntranceSoundOption[];
  selected?: string | null;
  community?: string;
  saveFailed?: boolean;
}): JSX.Element {
  return (
    <KitStage mode={mode}>
      <EntranceSoundDialogView
        open
        onClose={noop}
        state={state}
        communityName={community}
        sounds={sounds}
        selected={selected}
        saveFailed={saveFailed}
        onChoose={noop}
        onRetry={noop}
        preview={
          selected === null ? undefined : (
            <Button variant="soft" size="sm">
              Play
            </Button>
          )
        }
      />
    </KitStage>
  );
}

export const Loading = () => <Stage state="loading" />;
export const LoadFailed = () => <Stage state="failed" />;
export const NonePicked = () => <Stage />;
export const Picked = () => <Stage selected="s-1" />;
export const PickedLight = () => <Stage mode="light" selected="s-1" />;
export const LongNames = () => <Stage sounds={LONG} selected="s-2" community="The Very Long Community Name Appreciation Society" />;
export const NoSounds = () => <Stage state="noSounds" sounds={[]} />;
/** No right to use the soundboard and nothing picked: the field is off. */
export const NoRight = () => <Stage state="noRight" />;
/** No right, with a stored choice: it can still be set to None. */
export const NoRightWithChoice = () => <Stage state="noRight" selected="s-1" />;
export const Deleted = () => <Stage state="deleted" />;
export const SaveFailed = () => <Stage selected="s-1" saveFailed />;
export const Phone = () => <Stage selected="s-1" />;
Phone.meta = { viewports: ['phone'] };
