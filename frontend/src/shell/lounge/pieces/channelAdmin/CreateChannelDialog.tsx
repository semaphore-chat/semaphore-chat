/**
 * Create channel (#848 C4 U3a part 2), from the Channels section's button and the channel list's "+": the name
 * (required, trimmed, at most 100 characters, kept as typed), Text or Voice, and Private. On success it opens the new
 * channel, as Discord does. A bottom sheet on a phone.
 */
import { startTransition, useState, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert, Button, RadioGroup, Stack, Switch, TextField } from '../../../../kit';
import { CHANNEL_NAME_MAX, channelNameError, channelPath, channelSaveMessage, useCreateChannel, type NewChannelType } from '../../../../data/channelAdmin';
import { logger } from '../../../../utils/logger';
import { AdaptiveDialog } from './AdaptiveDialog';

const TYPE_OPTIONS = [
  { value: 'TEXT', label: 'Text', description: 'Messages, pictures, links and files.' },
  { value: 'VOICE', label: 'Voice', description: 'Talk, share your screen and turn on video.' },
];

export interface CreateChannelDialogProps {
  communityId: string;
  open: boolean;
  onClose(): void;
  /** The type picked when it opens (the voice rooms' "+" starts on Voice). Read at mount: key the dialog on it. */
  initialType?: NewChannelType;
}

export function CreateChannelDialog({ communityId, open, onClose, initialType = 'TEXT' }: CreateChannelDialogProps): JSX.Element {
  const navigate = useNavigate();
  const { create, creating } = useCreateChannel(communityId);
  const [name, setName] = useState('');
  const [type, setType] = useState<NewChannelType>(initialType);
  const [isPrivate, setIsPrivate] = useState(false);
  const [tried, setTried] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const error = channelNameError(name);
  const reset = () => {
    setName('');
    setType(initialType);
    setIsPrivate(false);
    setTried(false);
    setFailure(null);
  };
  const close = () => {
    if (creating) return;
    onClose();
    reset();
  };
  const submit = async () => {
    setTried(true);
    setFailure(null);
    if (error !== null) return;
    try {
      const created = await create({ name, type, isPrivate });
      onClose();
      reset();
      startTransition(() => void navigate(channelPath(communityId, created.id)));
    } catch (cause) {
      logger.error('Failed to create a channel:', cause);
      setFailure(channelSaveMessage(cause, 'create'));
    }
  };

  return (
    <AdaptiveDialog
      open={open}
      onClose={close}
      title="Create channel"
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={creating}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={creating}>
            Create channel
          </Button>
        </>
      }
    >
      <Stack gap="lg">
        <RadioGroup label="Channel type" value={type} onChange={(value) => setType(value as NewChannelType)} options={TYPE_OPTIONS} />
        <TextField
          label="Channel name"
          value={name}
          onChange={setName}
          placeholder={type === 'TEXT' ? 'new-channel' : 'Lounge'}
          required
          maxLength={CHANNEL_NAME_MAX + 20}
          error={tried ? (error ?? undefined) : undefined}
          onKeyDown={(event) => {
            if (event.key === 'Enter') {
              event.preventDefault();
              void submit();
            }
          }}
        />
        <Switch
          label="Private channel"
          description="Only members you add can see it."
          checked={isPrivate}
          onChange={setIsPrivate}
        />
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
      </Stack>
    </AdaptiveDialog>
  );
}
