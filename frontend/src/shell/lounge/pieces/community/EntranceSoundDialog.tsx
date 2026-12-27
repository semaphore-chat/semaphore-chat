/**
 * "Entrance sound" (the community menu, and the foot of the call's soundboard): pick one of the community's
 * soundboard sounds to play when you join its voice channels, or None. "Play" previews it on this device only.
 *
 * `EntranceSoundDialogView` is the arrangement (stories and tests feed it a state); `EntranceSoundDialog` reads
 * `useEntranceSound`.
 */
import { useRef, useState, type JSX, type ReactNode } from 'react';
import { Button, Dialog, LoadState, SelectField, Skeleton, Stack, Text, type LoadController, type SelectOption } from '../../../../kit';
import {
  ENTRANCE_DELETED,
  ENTRANCE_EMPTY,
  ENTRANCE_LOAD_FAILED,
  ENTRANCE_NONE,
  ENTRANCE_NO_RIGHT,
  ENTRANCE_PLAY,
  ENTRANCE_SAVE_FAILED,
  ENTRANCE_STOP,
  ENTRANCE_TITLE,
  ENTRANCE_UNNAMED,
  entranceNote,
  useEntranceSound,
  type EntranceState,
} from '../../../../data/entranceSound';
import { useAuthenticatedFile } from '../../../../hooks/useAuthenticatedFile';

export interface EntranceSoundOption {
  id: string;
  name: string;
  emoji?: string | null;
}

export interface EntranceSoundDialogViewProps {
  open: boolean;
  onClose(): void;
  state: EntranceState;
  communityName: string;
  sounds: readonly EntranceSoundOption[];
  /** The picked sound, or null for none. */
  selected: string | null;
  saveFailed?: boolean;
  onChoose(soundId: string | null): void;
  onRetry(): void;
  /** The picked sound's Play button; left out, a Play that is off (nothing picked). */
  preview?: ReactNode;
}

const NONE = 'none';
/** A value no option has: the field shows None, and picking None still counts as a change. */
const GONE = 'gone';

const SKELETON = <Skeleton shape="rect" height="md" />;

export function EntranceSoundDialogView({
  open,
  onClose,
  state,
  communityName,
  sounds,
  selected,
  saveFailed = false,
  onChoose,
  onRetry,
  preview,
}: EntranceSoundDialogViewProps): JSX.Element {
  const load: LoadController = {
    status: state === 'loading' ? 'loading' : state === 'failed' ? 'error' : state === 'noSounds' ? 'empty' : 'ready',
    error: null,
    retryable: true,
    refreshByUser: false,
    refresh: onRetry,
    retry: onRetry,
  };
  const options: SelectOption[] = [
    { value: NONE, label: ENTRANCE_NONE },
    // Without the right to use the soundboard, the only change left is to None.
    ...(state === 'noRight' ? sounds.filter((sound) => sound.id === selected) : sounds).map((sound) => ({
      value: sound.id,
      label: sound.emoji?.trim() ? `${sound.emoji.trim()} ${sound.name}` : sound.name,
    })),
  ];
  if (selected !== null && !options.some((option) => option.value === selected)) {
    options.push({ value: selected, label: ENTRANCE_UNNAMED });
  }
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={ENTRANCE_TITLE}
      description={state === 'noRight' ? ENTRANCE_NO_RIGHT : entranceNote(communityName)}
      actions={
        <Button variant="soft" onClick={onClose}>
          Close
        </Button>
      }
      size="sm"
    >
      <LoadState
        state={load}
        label={ENTRANCE_TITLE}
        skeleton={SKELETON}
        empty={<Text tone="secondary">{ENTRANCE_EMPTY}</Text>}
        errorTitle={ENTRANCE_LOAD_FAILED}
      >
        <Stack gap="sm">
          {state === 'deleted' && <Text tone="secondary">{ENTRANCE_DELETED}</Text>}
          <SelectField
            label={ENTRANCE_TITLE}
            labelHidden
            value={selected ?? (state === 'deleted' ? GONE : NONE)}
            placeholder={ENTRANCE_NONE}
            options={options}
            onChange={(value) => onChoose(value === NONE ? null : value)}
            disabled={state === 'noRight' && selected === null}
            error={saveFailed ? ENTRANCE_SAVE_FAILED : undefined}
          />
          {state !== 'noRight' && (
            <Stack gap="xs" align="start">
              {preview ?? (
                <Button variant="soft" size="sm" disabled>
                  {ENTRANCE_PLAY}
                </Button>
              )}
            </Stack>
          )}
        </Stack>
      </LoadState>
    </Dialog>
  );
}

/** Plays the picked clip here only; it stops when the dialog closes or another sound is picked. */
function PreviewButton({ fileId }: { fileId: string }): JSX.Element {
  const { blobUrl, error } = useAuthenticatedFile(fileId, { fetchBlob: true });
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const toggle = () => {
    const element = audio.current;
    if (!element) return;
    if (playing) {
      element.pause();
      element.currentTime = 0;
      setPlaying(false);
      return;
    }
    setPlaying(true);
    // jsdom's play() returns nothing; a browser's returns a promise.
    void Promise.resolve(element.play()).catch(() => setPlaying(false));
  };
  return (
    <>
      {/* eslint-disable-next-line jsx-a11y/media-has-caption -- hidden preview of a short sound effect; no speech to caption */}
      <audio ref={audio} src={blobUrl ?? undefined} hidden onEnded={() => setPlaying(false)} />
      <Button variant="soft" size="sm" disabled={blobUrl === null || error !== null} onClick={toggle}>
        {playing ? ENTRANCE_STOP : ENTRANCE_PLAY}
      </Button>
    </>
  );
}

export interface EntranceSoundDialogProps {
  communityId: string;
  open: boolean;
  onClose(): void;
}

export function EntranceSoundDialog({ communityId, open, onClose }: EntranceSoundDialogProps): JSX.Element {
  const { state, communityName, sounds, selected, saveFailed, choose, retry, reset } = useEntranceSound(communityId, open);
  const fileId = sounds.find((sound) => sound.id === selected)?.fileId;
  return (
    <EntranceSoundDialogView
      open={open}
      onClose={() => {
        reset();
        onClose();
      }}
      state={state}
      communityName={communityName}
      sounds={sounds}
      selected={selected}
      saveFailed={saveFailed}
      onChoose={choose}
      onRetry={retry}
      // Gone once closed, so a preview that is playing stops.
      preview={open && fileId !== undefined ? <PreviewButton key={fileId} fileId={fileId} /> : undefined}
    />
  );
}
