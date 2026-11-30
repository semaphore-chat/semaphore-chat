/**
 * The community soundboard on the voice stage: the kit PickerGrid of labelled cells (the sound's emoji, or a
 * speaker when it has none, over its name). Picking one plays it to everyone in the call and leaves the board open,
 * so a second clip is one press away.
 *
 * `RoomSoundboardView` is the arrangement (stories and tests feed it a status); `RoomSoundboard` reads
 * `useSoundboard`, which lists the community's sounds only while the board is open. Loading, empty and error are the
 * kit's LoadState, as in the Lounge's other screens, with Try again on a failure.
 */
import type { JSX } from 'react';
import {
  LoadState,
  PickerGrid,
  Skeleton,
  Stack,
  Text,
  type LoadController,
  type PickerGridSection,
} from '../../../../kit';
import { useSoundboard, type SoundboardSound, type SoundboardStatus } from '../../../../data/soundboard';

export interface RoomSoundboardViewProps {
  status: SoundboardStatus;
  sounds: readonly SoundboardSound[];
  play(fileId: string): void;
  retry(): void;
}

/** At least the classic soundboard's 320 px (20rem) in a Popover; in a Sheet it fills the Sheet's width. */
const PANEL_WIDTH = { minWidth: '20rem', maxWidth: '100%' } as const;

const SKELETON = (
  <Stack gap="sm">
    <Skeleton shape="rect" height="md" />
    <Skeleton shape="rect" height="md" />
    <Skeleton shape="rect" height="md" />
  </Stack>
);

export function RoomSoundboardView({ status, sounds, play, retry }: RoomSoundboardViewProps): JSX.Element {
  // The kit's load face wants a controller; this board's status is the simpler union the data hook reports.
  const loading = status === 'idle' || status === 'loading';
  const state: LoadController = {
    status: status === 'error' ? 'error' : loading ? 'loading' : sounds.length === 0 ? 'empty' : 'ready',
    error: null,
    retryable: true,
    refreshByUser: false,
    refresh: retry,
    retry,
  };
  const sections: PickerGridSection[] = [
    {
      id: 'sounds',
      items: sounds.map((sound) => ({
        id: sound.id,
        label: sound.name,
        glyph: sound.emoji?.trim() || '🔊',
      })),
    },
  ];
  return (
    <div style={PANEL_WIDTH}>
      <LoadState
        state={state}
        label="Soundboard"
        skeleton={SKELETON}
        empty={<Text tone="secondary">No sounds yet. An admin can add some in community settings.</Text>}
        errorTitle="Couldn't load the soundboard"
      >
        <PickerGrid
          label="Sounds"
          variant="labelled"
          sections={sections}
          onPick={(item) => {
            const picked = sounds.find((sound) => sound.id === item.id);
            if (picked !== undefined) play(picked.fileId);
          }}
        />
      </LoadState>
    </div>
  );
}

export interface RoomSoundboardProps {
  communityId: string;
  /** The board is on screen: its sounds are fetched then. A room overlay mounts it only while open. */
  open?: boolean;
}

export function RoomSoundboard({ communityId, open = true }: RoomSoundboardProps): JSX.Element {
  const { status, sounds, play, retry } = useSoundboard(communityId, open);
  return <RoomSoundboardView status={status} sounds={sounds} play={play} retry={retry} />;
}
