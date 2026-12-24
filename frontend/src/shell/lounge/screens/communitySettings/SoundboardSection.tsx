/**
 * Community settings > Soundboard (#848 C4, M2): the community's clips with their optional emoji, Play for a local
 * preview and Delete behind a confirm, and Add sound (name, emoji and the clip: MP3, WAV, OGG, WebM or AAC, 1MB at
 * most). The limits are checked before the upload, as the classic tab's dialog does.
 */
import { useRef, useState, type JSX } from 'react';
import {
  Alert,
  Button,
  Dialog,
  Icon,
  IconButton,
  ListRow,
  Skeleton,
  Stack,
  Table,
  Text,
  TextField,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
  type TableRow,
} from '../../../../kit';
import {
  SOUND_MAX_BYTES,
  soundEmojiError,
  soundFileError,
  soundNameError,
  soundNameFromFile,
  soundSaveMessage,
  useCommunitySounds,
  useSoundboardAdmin,
  type SoundboardRights,
} from '../../../../data/communitySoundboard';
import type { SoundboardSoundDto } from '../../../../api-client/types.gen';
import { useAuthenticatedFile } from '../../../../hooks/useAuthenticatedFile';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { SectionHeading } from '../settings/parts';

const DATE = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric', year: 'numeric' });

/** Plays the clip locally (the management preview, not a voice-channel sound). */
function SoundPreview({ sound, size }: { sound: Pick<SoundboardSoundDto, 'fileId' | 'name'>; size: 'sm' | 'md' }): JSX.Element {
  const { blobUrl, isLoadingBlob, error } = useAuthenticatedFile(sound.fileId, { fetchBlob: true });
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  if (isLoadingBlob) {
    // The control is there from the start (same place, same size); only its availability waits.
    return <IconButton icon="Play" label={`Loading ${sound.name}`} size={size} disabled />;
  }
  const unavailable = blobUrl === null || error !== null;
  const toggle = () => {
    const element = audio.current;
    if (!element) return;
    if (playing) {
      element.pause();
      element.currentTime = 0;
      setPlaying(false);
      return;
    }
    try {
      void element.play().catch(() => setPlaying(false));
      setPlaying(true);
    } catch {
      setPlaying(false);
    }
  };
  return (
    <>
      {/* eslint-disable-next-line jsx-a11y/media-has-caption -- hidden preview of a short sound effect; no speech to caption */}
      <audio ref={audio} src={blobUrl ?? undefined} hidden onEnded={() => setPlaying(false)} />
      <IconButton
        icon={playing ? 'X' : 'Play'}
        label={playing ? `Stop ${sound.name}` : `Play ${sound.name}`}
        size={size}
        disabled={unavailable}
        onClick={toggle}
      />
    </>
  );
}

function AddSoundDialog({
  communityId,
  open,
  onClose,
}: {
  communityId: string;
  open: boolean;
  onClose(): void;
}): JSX.Element {
  const { add, adding } = useSoundboardAdmin(communityId);
  const toasts = useToasts();
  const fileInput = useRef<HTMLInputElement>(null);
  const [name, setName] = useState('');
  const [emoji, setEmoji] = useState('');
  const [file, setFile] = useState<File | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [tried, setTried] = useState(false);

  const nameProblem = tried ? (name.trim() === '' ? 'Enter a name for the sound.' : soundNameError(name)) : name === '' ? null : soundNameError(name);
  const emojiProblem = soundEmojiError(emoji);

  const close = () => {
    if (adding) return;
    setName('');
    setEmoji('');
    setFile(null);
    setFailure(null);
    setTried(false);
    onClose();
  };
  const submit = async () => {
    setTried(true);
    // The name is checked here, not from the render's `nameProblem`: a name emptied since the last render would
    // otherwise pass and upload the clip before the create fails.
    const currentNameProblem = soundNameError(name);
    const fileProblem = soundFileError(file);
    if (currentNameProblem !== null || emojiProblem !== null || fileProblem !== null) {
      setFailure(
        [currentNameProblem, emojiProblem, fileProblem].filter((problem): problem is string => problem !== null).join(' '),
      );
      return;
    }
    setFailure(null);
    try {
      await add({ name, emoji, file: file as File });
      toasts.show({ id: 'sound-added', tone: 'positive', message: `Added ${name.trim()}` });
      close();
    } catch (error) {
      logger.error('Failed to add a soundboard sound:', error);
      setFailure(soundSaveMessage(error));
    }
  };

  return (
    <Dialog
      open={open}
      onClose={close}
      title="Add sound"
      description="A short clip members can play in voice channels."
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={adding}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={adding}>
            Add sound
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        <TextField
          label="Name"
          value={name}
          onChange={setName}
          placeholder="Air horn"
          error={nameProblem ?? undefined}
          maxLength={50}
          disabled={adding}
        />
        <TextField
          label="Emoji (optional)"
          value={emoji}
          onChange={setEmoji}
          placeholder="📯"
          error={emojiProblem ?? undefined}
          maxLength={16}
          disabled={adding}
        />
        <Stack gap="sm" direction="row" wrap>
          <Button
            variant="soft"
            startIcon={<Icon name="Music" size="sm" />}
            onClick={() => fileInput.current?.click()}
            disabled={adding}
          >
            {file ? 'Change file' : 'Choose audio file'}
          </Button>
          {file !== null && (
            <Text tone="secondary" as="p">
              {file.name}
            </Text>
          )}
        </Stack>
        <input
          ref={fileInput}
          type="file"
          accept="audio/mpeg,audio/wav,audio/ogg,audio/webm,audio/aac"
          hidden
          aria-label="Sound file"
          onChange={(event) => {
            const picked = event.target.files?.[0] ?? null;
            setFile(picked);
            setFailure(null);
            if (picked !== null && name.trim() === '') setName(soundNameFromFile(picked.name));
          }}
        />
        <Text tone="dim" as="p">
          MP3, WAV, OGG, WebM or AAC, up to {Math.round(SOUND_MAX_BYTES / (1024 * 1024))}MB.
        </Text>
      </Stack>
    </Dialog>
  );
}

export function SoundboardSection({ communityId, rights }: { communityId: string; rights: SoundboardRights }): JSX.Element {
  const { sounds, query } = useCommunitySounds(communityId, { enabled: rights.read });
  const { remove } = useSoundboardAdmin(communityId);
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const [adding, setAdding] = useState(false);
  const [target, setTarget] = useState<SoundboardSoundDto | null>(null);
  const confirm = useConfirmDestructive({
    title: `Delete ${target?.name ?? 'this sound'}?`,
    description: 'Members can no longer play it in voice channels. This cannot be undone.',
    confirmLabel: 'Delete sound',
    run: async () => {
      if (target !== null) await remove(target.id);
    },
    errorMessage: (error) => {
      logger.error('Failed to delete a soundboard sound:', error);
      return getErrorMessage(error, "Couldn't delete the sound. Try again.");
    },
    onDone: () => toasts.show({ id: 'sound-deleted', tone: 'positive', message: `Deleted ${target?.name ?? 'the sound'}` }),
  });

  const name = (sound: SoundboardSoundDto) => (
    <>
      <Text variant="section" as="span">
        {sound.emoji ?? '🔊'}
      </Text>{' '}
      <Text variant="name" as="span">
        {sound.name}
      </Text>
    </>
  );
  const actions = (sound: SoundboardSoundDto) => (
    <>
      <SoundPreview sound={sound} size={phone ? 'md' : 'sm'} />
      {rights.remove && (
        <IconButton
          icon="Trash2"
          label={`Delete ${sound.name}`}
          size={phone ? 'md' : 'sm'}
          onClick={() => {
            setTarget(sound);
            confirm.request();
          }}
        />
      )}
    </>
  );

  let body: JSX.Element;
  if (!rights.read) {
    body = <Alert severity="info">You don&apos;t have permission to listen to this community&apos;s soundboard.</Alert>;
  } else if (query.isPending) {
    body = (
      <div role="status" aria-label="Loading the soundboard">
        <Stack gap="sm">
          {[0, 1, 2, 3].map((row) => (
            <Skeleton key={row} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  } else if (query.isError && sounds.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the soundboard.
      </Alert>
    );
  } else if (sounds.length === 0) {
    body = <Text tone="secondary">No sounds yet. Add a clip members can play in voice.</Text>;
  } else if (phone) {
    body = (
      <Stack gap="xs">
        {sounds.map((sound) => (
          <ListRow
            key={sound.id}
            size="lg"
            primary={sound.name}
            secondary={sound.emoji ? `${sound.emoji} · Added ${DATE.format(new Date(sound.createdAt))}` : `Added ${DATE.format(new Date(sound.createdAt))}`}
            leading={<Icon name="Music" size="md" tone="secondary" />}
            trailing={actions(sound)}
          />
        ))}
      </Stack>
    );
  } else {
    const rows: TableRow[] = sounds.map((sound) => ({
      id: sound.id,
      cells: {
        name: name(sound),
        added: `Added ${DATE.format(new Date(sound.createdAt))}`,
        actions: actions(sound),
      },
    }));
    body = (
      <Table
        label="Soundboard"
        columns={[
          { id: 'name', header: 'Sound' },
          { id: 'added', header: 'Added' },
          { id: 'actions', header: 'Actions', align: 'end' },
        ]}
        rows={rows}
      />
    );
  }

  return (
    <Stack gap="lg">
      <SectionHeading
        title="Soundboard"
        description="Short clips members can play for everyone while connected to a voice channel."
      />
      <Stack gap="sm" direction="row" wrap>
        {rights.create && (
          <Button variant="primary" startIcon={<Icon name="Plus" size="sm" />} onClick={() => setAdding(true)}>
            Add sound
          </Button>
        )}
      </Stack>
      {body}
      <AddSoundDialog communityId={communityId} open={adding} onClose={() => setAdding(false)} />
      {confirm.dialog}
    </Stack>
  );
}
