/**
 * Community settings > Channels (#848 C4 U3a part 2): the text channels and the voice rooms, each in position order,
 * with a type icon and a lock when private. "Create channel" sits at the top. Move up and Move down (buttons, not drag:
 * the classic list's, and the keyboard's) and Edit need `UPDATE_CHANNEL`; Delete needs `DELETE_CHANNEL` and asks
 * first. On a phone a row's actions are one "More" menu. Everything acts at once: there is no unsaved bar.
 */
import { useRef, useState, type JSX } from 'react';
import {
  Alert,
  Button,
  Icon,
  IconButton,
  ListRow,
  Menu,
  Skeleton,
  Stack,
  Text,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
  type MenuEntry,
} from '../../../../kit';
import { useCommunityChannels } from '../../../../data/channels';
import { canDeleteChannel, useDeleteChannel, useMoveChannel, type ChannelAdminRights } from '../../../../data/channelAdmin';
import type { Channel } from '../../../../types/channel.type';
import { logger } from '../../../../utils/logger';
import { useChannelDialogs } from '../../pieces/channelAdmin/useChannelDialogs';
import { SectionHeading } from '../settings/parts';

/** "#clips" for a text channel; a voice room's own name. */
export const channelLabel = (channel: Pick<Channel, 'name' | 'type'>) => (channel.type === 'TEXT' ? `#${channel.name}` : channel.name);

interface RowActions {
  onMove(channel: Channel, direction: 'up' | 'down'): void;
  onEdit(channel: Channel): void;
  onDelete(channel: Channel): void;
}

function ChannelTypeIcon({ channel }: { channel: Channel }): JSX.Element {
  return (
    // One width for every row (with or without the lock), so the names line up.
    <span style={{ display: 'inline-flex', alignItems: 'center', gap: 2, width: 38 }}>
      <Icon name={channel.type === 'VOICE' ? 'Volume2' : 'Hash'} />
      {channel.isPrivate && <Icon name="Lock" size="xs" tone="secondary" tip="Private channel" />}
    </span>
  );
}

function RowMenu({ channel, items }: { channel: Channel; items: MenuEntry[] }): JSX.Element {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const label = `More for ${channelLabel(channel)}`;
  return (
    <>
      <IconButton
        ref={button}
        icon="Ellipsis"
        label={label}
        size="md"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((was) => !was)}
      />
      <Menu
        open={open}
        anchor={button.current}
        onClose={() => setOpen(false)}
        label={label}
        placement="bottom-end"
        items={items.map((item) =>
          'onSelect' in item
            ? {
                ...item,
                onSelect: () => {
                  setOpen(false);
                  item.onSelect();
                },
              }
            : item,
        )}
      />
    </>
  );
}

function ChannelGroup({
  title,
  channels,
  rights,
  moving,
  actions,
}: {
  title: string;
  channels: Channel[];
  rights: ChannelAdminRights;
  moving: boolean;
  actions: RowActions;
}): JSX.Element | null {
  const phone = useWidthRange() === 'phone';
  if (channels.length === 0) return null;
  return (
    <Stack gap="xs">
      <Text variant="section" tone="secondary" as="h3">
        {title}
      </Text>
      <div role="list" aria-label={title}>
        {channels.map((channel, index) => {
          const label = channelLabel(channel);
          const first = index === 0;
          const last = index === channels.length - 1;
          const deletable = canDeleteChannel(channel, rights);
          let trailing: JSX.Element | undefined;
          if (phone) {
            const items: MenuEntry[] = [
              ...(rights.update
                ? [
                    { id: 'up', label: 'Move up', icon: 'ChevronUp' as const, disabled: first || moving, onSelect: () => actions.onMove(channel, 'up') },
                    { id: 'down', label: 'Move down', icon: 'ChevronDown' as const, disabled: last || moving, onSelect: () => actions.onMove(channel, 'down') },
                    { id: 'edit', label: 'Edit channel', icon: 'Pencil' as const, onSelect: () => actions.onEdit(channel) },
                  ]
                : []),
              ...(deletable ? [{ id: 'delete', label: 'Delete channel', icon: 'Trash2' as const, tone: 'danger' as const, onSelect: () => actions.onDelete(channel) }] : []),
            ];
            trailing = items.length > 0 ? <RowMenu channel={channel} items={items} /> : undefined;
          } else if (rights.update || deletable) {
            trailing = (
              <>
                {rights.update && (
                  <>
                    <IconButton icon="ChevronUp" label={`Move ${label} up`} size="sm" disabled={first || moving} onClick={() => actions.onMove(channel, 'up')} />
                    <IconButton icon="ChevronDown" label={`Move ${label} down`} size="sm" disabled={last || moving} onClick={() => actions.onMove(channel, 'down')} />
                    <IconButton icon="Pencil" label={`Edit ${label}`} size="sm" onClick={() => actions.onEdit(channel)} />
                  </>
                )}
                {deletable && <IconButton icon="Trash2" label={`Delete ${label}`} size="sm" onClick={() => actions.onDelete(channel)} />}
              </>
            );
          }
          return (
            <div role="listitem" key={channel.id}>
              <ListRow
                primary={channel.name}
                leading={<ChannelTypeIcon channel={channel} />}
                trailingLabel={channel.isPrivate ? 'private' : undefined}
                trailing={trailing}
              />
            </div>
          );
        })}
      </div>
    </Stack>
  );
}

export function ChannelsSection({ communityId, rights }: { communityId: string; rights: ChannelAdminRights }): JSX.Element {
  const { text, voice, query } = useCommunityChannels(communityId);
  const { move, moving } = useMoveChannel(communityId);
  const { remove } = useDeleteChannel();
  const toasts = useToasts();
  const { openCreate, openEdit, dialogs } = useChannelDialogs(communityId, { webhooks: rights.webhooks });
  const [target, setTarget] = useState<Channel | null>(null);
  const confirm = useConfirmDestructive({
    title: `Delete ${target ? channelLabel(target) : 'this channel'}?`,
    description: 'Messages in it will be gone for everyone.',
    confirmLabel: 'Delete channel',
    run: async () => {
      if (target !== null) await remove(target.id);
    },
    errorMessage: () => "Couldn't delete the channel. Try again.",
  });

  const actions: RowActions = {
    onMove: (channel, direction) => {
      move(channel.id, direction).catch((error: unknown) => {
        logger.error('Failed to move a channel:', error);
        toasts.show({ id: 'channel-move', tone: 'danger', message: `Couldn't move ${channelLabel(channel)}. Try again.` });
      });
    },
    onEdit: openEdit,
    onDelete: (channel) => {
      setTarget(channel);
      confirm.request();
    },
  };

  let body: JSX.Element;
  if (query.isPending) {
    body = (
      <div role="status" aria-label="Loading channels">
        <Stack gap="sm">
          {[0, 1, 2, 3].map((row) => (
            <Skeleton key={row} shape="rect" height="md" />
          ))}
        </Stack>
      </div>
    );
  } else if (query.isError && text.length === 0 && voice.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the channels.
      </Alert>
    );
  } else if (text.length === 0 && voice.length === 0) {
    body = (
      <Text tone="secondary" as="p">
        No channels yet. Create one to get people talking.
      </Text>
    );
  } else {
    body = (
      <Stack gap="lg">
        <ChannelGroup title="Text channels" channels={text} rights={rights} moving={moving} actions={actions} />
        <ChannelGroup title="Voice channels" channels={voice} rights={rights} moving={moving} actions={actions} />
      </Stack>
    );
  }

  return (
    <Stack gap="lg">
      <SectionHeading title="Channels" description="Text channels and voice rooms, in the order the channel list shows them." />
      {rights.create && (
        <Stack gap="sm" direction="row" wrap>
          <Button variant="primary" startIcon={<Icon name="Plus" size="sm" />} onClick={() => openCreate()}>
            Create channel
          </Button>
        </Stack>
      )}
      {body}
      {dialogs}
      {confirm.dialog}
    </Stack>
  );
}
