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
  Button,
  LoadState,
  PickerGrid,
  Skeleton,
  Stack,
  Text,
  type LoadController,
  type PickerGridSection,
} from '../../../../kit';
import {
  useSoundboard,
  useSoundboardBoard,
  type SoundboardSound,
  type SoundboardStatus,
} from '../../../../data/soundboard';
import { ENTRANCE_TITLE } from '../../../../data/entranceSound';
import { useHasOwnEntrance } from '../../../../data/entranceSound';

export interface RoomSoundboardViewProps {
  status: SoundboardStatus;
  sounds: readonly SoundboardSound[];
  play(sound: SoundboardSound): void;
  retry(): void;
  /** Why you can't play right now (deafened, muted by a moderator, may not speak). */
  blockedReason?: string | null;
  /** The server said to wait: the sounds are off for a moment. */
  coolingDown?: boolean;
  /** Your sound that is playing: offers Stop. */
  playingSoundId?: string | null;
  stop?(): void;
  /** The "Entrance sound" button at the foot, offered whatever the board's state. */
  onEntranceSound?(): void;
}

/** At least 320 px (20rem) in a Popover; in a Sheet it fills the Sheet's width. */
const PANEL_WIDTH = { minWidth: '20rem', maxWidth: '100%' } as const;

const SKELETON = (
  <Stack gap="sm">
    <Skeleton shape="rect" height="md" />
    <Skeleton shape="rect" height="md" />
    <Skeleton shape="rect" height="md" />
  </Stack>
);

export function RoomSoundboardView({
  status,
  sounds,
  play,
  retry,
  blockedReason = null,
  coolingDown = false,
  playingSoundId = null,
  stop,
  onEntranceSound,
}: RoomSoundboardViewProps): JSX.Element {
  const playing = sounds.find((sound) => sound.id === playingSoundId);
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
        <Stack gap="sm">
          {blockedReason !== null && (
            <Stack gap="xs" inset="sm">
              <Text variant="meta" tone="secondary">
                {blockedReason}
              </Text>
            </Stack>
          )}
          <PickerGrid
            label="Sounds"
            variant="labelled"
            sections={sections}
            disabled={blockedReason !== null || coolingDown}
            onPick={(item) => {
              const picked = sounds.find((sound) => sound.id === item.id);
              if (picked !== undefined) play(picked);
            }}
          />
          {playing !== undefined && stop !== undefined && (
            <Stack gap="xs" inset="sm">
              <Button variant="soft" size="sm" fullWidth onClick={stop}>
                {`Stop ${playing.name}`}
              </Button>
            </Stack>
          )}
        </Stack>
      </LoadState>
      {onEntranceSound !== undefined && (
        <Stack gap="xs" inset="sm">
          <Button variant="text" size="sm" fullWidth onClick={onEntranceSound}>
            {ENTRANCE_TITLE}
          </Button>
        </Stack>
      )}
    </div>
  );
}

export interface RoomSoundboardProps {
  communityId: string;
  /** The board is on screen: its sounds are fetched then. A room overlay mounts it only while open. */
  open?: boolean;
  /** Offered only where you have an entrance sound to pick (`useHasOwnEntrance`). */
  onEntranceSound?(): void;
}

export function RoomSoundboard({ communityId, open = true, onEntranceSound }: RoomSoundboardProps): JSX.Element {
  const { status, sounds, play, retry } = useSoundboard(communityId, open);
  const board = useSoundboardBoard();
  const hasEntrance = useHasOwnEntrance(communityId);
  return (
    <RoomSoundboardView
      status={status}
      sounds={sounds}
      play={play}
      retry={retry}
      onEntranceSound={hasEntrance ? onEntranceSound : undefined}
      {...board}
    />
  );
}
