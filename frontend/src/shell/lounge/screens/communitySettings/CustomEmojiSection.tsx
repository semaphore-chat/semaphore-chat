/**
 * Community settings > Custom emoji (#848 C4, M2): the community's emoji as a list with their picture and
 * `:shortcode:`, and the upload form above it: choose a PNG, GIF or WebP (256KB at most), type a shortcode and add it.
 * Delete asks first, with the warning that messages fall back to the shortcode text. The server's limits are checked
 * before anything is uploaded, so the form says why instead of the upload failing.
 */
import { useRef, useState, type JSX } from 'react';
import {
  Alert,
  Avatar,
  Button,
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
  EMOJI_MAX_BYTES,
  emojiAddedOn,
  emojiFileError,
  emojiNameError,
  emojiSaveMessage,
  useCommunityEmojis,
  useEmojiAdmin,
} from '../../../../data/communityEmoji';
import type { CustomEmojiDto } from '../../../../api-client/types.gen';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { SectionHeading } from '../settings/parts';

function EmojiPicture({ emoji }: { emoji: Pick<CustomEmojiDto, 'fileId' | 'name'> }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(emoji.fileId);
  return <Avatar decorative name={`:${emoji.name}:`} src={blobUrl ?? undefined} shape="rounded" size="sm" />;
}

export function CustomEmojiSection({ communityId }: { communityId: string }): JSX.Element {
  const { emojis, query } = useCommunityEmojis(communityId);
  const { create, remove, creating } = useEmojiAdmin(communityId);
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const fileInput = useRef<HTMLInputElement>(null);
  const [name, setName] = useState('');
  const [file, setFile] = useState<File | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [target, setTarget] = useState<CustomEmojiDto | null>(null);

  const nameError = name === '' ? null : emojiNameError(name);
  const confirm = useConfirmDestructive({
    title: `Delete :${target?.name ?? 'this emoji'}:?`,
    description: 'Messages that use it fall back to the shortcode text. This cannot be undone.',
    confirmLabel: 'Delete emoji',
    run: async () => {
      if (target !== null) await remove(target.id);
    },
    errorMessage: (error) => {
      logger.error('Failed to delete a custom emoji:', error);
      return getErrorMessage(error, "Couldn't delete the emoji. Try again.");
    },
    onDone: () => toasts.show({ id: 'emoji-deleted', tone: 'positive', message: `Deleted :${target?.name ?? 'the emoji'}:` }),
  });

  const reset = () => {
    setName('');
    setFile(null);
    setFormError(null);
    if (fileInput.current) fileInput.current.value = '';
  };
  const submit = async () => {
    const nameProblem = name === '' ? 'Enter a shortcode for the emoji.' : emojiNameError(name);
    const fileProblem = emojiFileError(file);
    if (nameProblem !== null || fileProblem !== null) {
      setFormError([nameProblem, fileProblem].filter((problem): problem is string => problem !== null).join(' '));
      return;
    }
    setFormError(null);
    try {
      await create(name, file as File);
      toasts.show({ id: 'emoji-added', tone: 'positive', message: `Added :${name}:` });
      reset();
    } catch (error) {
      logger.error('Failed to add a custom emoji:', error);
      setFormError(emojiSaveMessage(error));
    }
  };

  const actions = (emoji: CustomEmojiDto) => (
    <IconButton
      icon="Trash2"
      label={`Delete :${emoji.name}:`}
      size={phone ? 'md' : 'sm'}
      onClick={() => {
        setTarget(emoji);
        confirm.request();
      }}
    />
  );

  let body: JSX.Element;
  if (query.isPending) {
    body = (
      <div role="status" aria-label="Loading custom emoji">
        <Stack gap="sm">
          {[0, 1, 2, 3].map((row) => (
            <Skeleton key={row} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  } else if (query.isError && emojis.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the custom emoji.
      </Alert>
    );
  } else if (emojis.length === 0) {
    body = <Text tone="secondary">No custom emoji yet. Upload one to give messages a house flavour.</Text>;
  } else if (phone) {
    body = (
      <Stack gap="xs">
        {emojis.map((emoji) => (
          <ListRow
            key={emoji.id}
            size="lg"
            primary={`:${emoji.name}:`}
            secondary={`Added ${emojiAddedOn(emoji.createdAt)}`}
            leading={<EmojiPicture emoji={emoji} />}
            trailing={actions(emoji)}
          />
        ))}
      </Stack>
    );
  } else {
    const rows: TableRow[] = emojis.map((emoji) => ({
      id: emoji.id,
      cells: {
        picture: <EmojiPicture emoji={emoji} />,
        shortcode: <Text variant="name">{`:${emoji.name}:`}</Text>,
        added: `Added ${emojiAddedOn(emoji.createdAt)}`,
        actions: actions(emoji),
      },
    }));
    body = (
      <Table
        label="Custom emoji"
        columns={[
          { id: 'picture', header: 'Emoji' },
          { id: 'shortcode', header: 'Shortcode' },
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
        title="Custom emoji"
        description="Small images members can use as :shortcode: in messages and reactions."
      />
      <Stack gap="sm">
        <TextField
          label="Shortcode"
          value={name}
          onChange={(value) => setName(value.toLowerCase())}
          placeholder="party_blob"
          helper="Lowercase letters, numbers and underscores, 2-32 characters, at least one letter."
          error={nameError ?? undefined}
          maxLength={32}
          disabled={creating}
        />
        <Stack gap="sm" direction="row" wrap>
          <Button
            variant="soft"
            startIcon={<Icon name="Image" size="sm" />}
            onClick={() => fileInput.current?.click()}
            disabled={creating}
          >
            {file ? 'Change image' : 'Choose image'}
          </Button>
          {file !== null && (
            <Text tone="secondary" as="p">
              {file.name}
            </Text>
          )}
          <Button variant="primary" onClick={() => void submit()} loading={creating}>
            Add emoji
          </Button>
        </Stack>
        <Text tone="dim" as="p">
          PNG, GIF or WebP, up to {Math.round(EMOJI_MAX_BYTES / 1024)}KB.
        </Text>
        <input
          ref={fileInput}
          type="file"
          accept="image/png,image/gif,image/webp"
          hidden
          aria-label="Emoji image"
          onChange={(event) => {
            setFile(event.target.files?.[0] ?? null);
            setFormError(null);
          }}
        />
        {formError !== null && <Alert severity="danger">{formError}</Alert>}
      </Stack>
      {body}
      {confirm.dialog}
    </Stack>
  );
}
