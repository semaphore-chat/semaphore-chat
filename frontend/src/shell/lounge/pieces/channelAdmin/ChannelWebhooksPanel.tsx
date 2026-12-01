/**
 * The channel editor's Webhooks tab (#848 C4 U3a part 2), for a text channel and someone with `MANAGE_WEBHOOKS`: the
 * channel's webhooks, Create (a name, at most 80 characters, and an optional avatar address) and Delete. A new
 * webhook's secret URL shows once, with Copy. Everything acts at once: the editor's Save is not involved.
 */
import { useState, type JSX } from 'react';
import {
  Alert,
  Avatar,
  Button,
  Card,
  Icon,
  IconButton,
  ListRow,
  Skeleton,
  Stack,
  Text,
  TextField,
  personColour,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
} from '../../../../kit';
import { WEBHOOK_NAME_MAX, useChannelWebhooks, webhookNameError } from '../../../../data/channelAdmin';
import { useLoadRemoteContent } from '../../../../hooks/useLoadRemoteContent';
import { copyToClipboard } from '../../../../utils/clipboard';
import { logger } from '../../../../utils/logger';

const created = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' });

export interface ChannelWebhooksPanelProps {
  channelId: string;
  /** The create's secret URL, owned by the editor so a tab switch does not lose it. */
  secretUrl: string | null;
  onSecretUrlChange(secretUrl: string | null): void;
}

export function ChannelWebhooksPanel({ channelId, secretUrl, onSecretUrlChange }: ChannelWebhooksPanelProps): JSX.Element {
  const { webhooks, query, create, remove, creating } = useChannelWebhooks(channelId);
  // An avatar address points at another site: with remote content off, the initial only.
  const remote = useLoadRemoteContent();
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const [name, setName] = useState('');
  const [avatarUrl, setAvatarUrl] = useState('');
  const [tried, setTried] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [target, setTarget] = useState<{ id: string; name: string } | null>(null);
  const confirm = useConfirmDestructive({
    title: `Delete ${target?.name ?? 'this webhook'}?`,
    description: 'Its URL stops working at once. Messages it posted stay.',
    confirmLabel: 'Delete webhook',
    run: async () => {
      if (target !== null) await remove(target.id);
    },
    errorMessage: () => "Couldn't delete the webhook. Try again.",
  });

  const error = webhookNameError(name);
  const submit = async () => {
    setTried(true);
    setFailure(null);
    if (error !== null) return;
    try {
      onSecretUrlChange(await create({ name, avatarUrl }));
      setName('');
      setAvatarUrl('');
      setTried(false);
    } catch (cause) {
      logger.error('Failed to create a webhook:', cause);
      setFailure("Couldn't create the webhook. Check the avatar address and try again.");
    }
  };
  const copy = async (url: string) => {
    try {
      await copyToClipboard(url);
      toasts.show({ id: 'webhook-copied', tone: 'positive', message: 'Webhook URL copied' });
    } catch (cause) {
      logger.error('Failed to copy the webhook URL:', cause);
      toasts.show({ id: 'webhook-copied', tone: 'danger', message: "Couldn't copy the URL. Select it and copy it yourself." });
    }
  };

  let list: JSX.Element;
  if (query.isPending) {
    list = (
      <div role="status" aria-label="Loading webhooks">
        <Skeleton shape="text" lines={2} />
      </div>
    );
  } else if (query.isError && webhooks.length === 0) {
    list = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the webhooks.
      </Alert>
    );
  } else if (webhooks.length === 0) {
    list = (
      <Text tone="secondary" as="p">
        No webhooks yet.
      </Text>
    );
  } else {
    list = (
      <Stack gap="xs">
        {webhooks.map((webhook) => (
          <ListRow
            key={webhook.id}
            primary={webhook.name}
            secondary={`Created ${created.format(new Date(webhook.createdAt))}`}
            size="lg"
            leading={<Avatar decorative name={webhook.name} src={remote ? (webhook.avatarUrl ?? undefined) : undefined} colour={personColour(webhook.id)} size="sm" />}
            trailing={
              <IconButton
                icon="Trash2"
                label={`Delete webhook ${webhook.name}`}
                size={phone ? 'md' : 'sm'}
                onClick={() => {
                  setTarget({ id: webhook.id, name: webhook.name });
                  confirm.request();
                }}
              />
            }
          />
        ))}
      </Stack>
    );
  }

  return (
    <Stack gap="lg">
      <Text tone="secondary" as="p">
        Webhooks let other tools post plain-text messages here. Anyone with a webhook&apos;s URL can post as it, so keep it secret.
      </Text>
      {secretUrl !== null && (
        <Card>
          <Stack gap="sm">
            <Text variant="name" as="h3">
              Copy the URL now
            </Text>
            <Text tone="secondary" as="p">
              You won&apos;t see it again.
            </Text>
            <Text as="p">
              <span style={{ overflowWrap: 'anywhere', userSelect: 'all' }} aria-label="Webhook URL">
                {secretUrl}
              </span>
            </Text>
            <Stack gap="sm" direction="row" wrap>
              <Button variant="primary" startIcon={<Icon name="Copy" size="sm" />} onClick={() => void copy(secretUrl)}>
                Copy URL
              </Button>
              <Button variant="ghost" onClick={() => onSecretUrlChange(null)}>
                Done
              </Button>
            </Stack>
          </Stack>
        </Card>
      )}
      <Stack gap="md">
        <TextField
          label="Webhook name"
          value={name}
          onChange={setName}
          placeholder="CI bot"
          maxLength={WEBHOOK_NAME_MAX + 20}
          error={tried ? (error ?? undefined) : undefined}
        />
        <TextField label="Avatar address (optional)" type="url" value={avatarUrl} onChange={setAvatarUrl} placeholder="https://example.com/bot.png" />
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        <div>
          <Button variant="soft" startIcon={<Icon name="Plus" size="sm" />} onClick={() => void submit()} loading={creating}>
            Create webhook
          </Button>
        </div>
      </Stack>
      {list}
      {confirm.dialog}
    </Stack>
  );
}
