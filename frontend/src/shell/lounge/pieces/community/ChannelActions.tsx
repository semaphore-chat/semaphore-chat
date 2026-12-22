/**
 * A channel row's actions (#1236), in the native client's words and order: Mark as read, then the channel's
 * notification level. A kit Menu at the cursor (or beside the row for the keyboard); a Sheet where the device is
 * touch-first, as a message's actions are.
 *
 * The channel's level is read only here, once its actions were asked for.
 */
import type { JSX } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Icon, ListRow, Menu, Sheet, Stack, useToasts, useWidthRange, type IconName, type MenuEntry, type RowActionsRequest } from '../../../../kit';
import { CHANNEL_LEVEL_TEXT, useChannelNotifications, type ChannelLevelChoice, type ChannelNotifications } from '../../../../data/channelNotifications';
import { readReceiptsControllerGetUnreadCountsQueryKey } from '../../../../api-client/@tanstack/react-query.gen';
import { markConversationRead } from '../../../../utils/markConversationRead';
import { useTouchFirst } from '../../../../data/touchFirst';
import { useChannelUnread } from '../../../../data/unread';

const CHOICES: readonly ChannelLevelChoice[] = ['all', 'mentions', 'none', 'default'];
const ICON: Record<ChannelLevelChoice, IconName> = { all: 'BellRing', mentions: 'AtSign', none: 'BellOff', default: 'Bell' };

export interface ChannelActionsViewProps {
  open: boolean;
  name: string;
  /** How they were asked for: where the Menu opens. */
  request: RowActionsRequest;
  /** A Sheet, not a Menu. */
  touch: boolean;
  /** There is something to mark as read. */
  unread: boolean;
  notifications: Pick<ChannelNotifications, 'choice' | 'defaultLevel' | 'known' | 'busy'>;
  onMarkRead(): void;
  onChoose(choice: ChannelLevelChoice): void;
  onClose(): void;
}

export function ChannelActionsView({ open, name, request, touch, unread, notifications, onMarkRead, onChoose, onClose }: ChannelActionsViewProps): JSX.Element {
  const { choice, defaultLevel, known, busy } = notifications;
  const levels = CHOICES.map((level) => ({
    level,
    label:
      level !== 'default'
        ? CHANNEL_LEVEL_TEXT[level]
        : // The default's own level is named only while it is the one that applies (the native client's words).
          known && choice === 'default'
          ? `Use default (${CHANNEL_LEVEL_TEXT[defaultLevel]})`
          : 'Use default',
    // A change over a level not read yet could not be told from the old one.
    chosen: known && choice === level,
    disabled: !known || busy,
  }));

  if (!touch) {
    const items: MenuEntry[] = [
      { id: 'mark-read', label: 'Mark as read', icon: 'Check', disabled: !unread, onSelect: onMarkRead },
      { id: 'divider', divider: true },
      ...levels.map(({ level, label, chosen, disabled }) => ({
        id: level,
        label,
        icon: ICON[level],
        checked: chosen,
        disabled,
        onSelect: () => onChoose(level),
      })),
    ];
    return (
      <Menu
        open={open}
        anchor={request.anchor}
        point={request.via === 'keyboard' ? undefined : { x: request.x, y: request.y }}
        onClose={onClose}
        label={`${name} channel menu`}
        items={items}
      />
    );
  }

  const run = (action: () => void) => {
    onClose();
    action();
  };
  return (
    <Sheet open={open} onClose={onClose} title={`#${name}`} opener={request.anchor}>
      <Stack gap="xs">
        <ListRow primary="Mark as read" leading={<Icon name="Check" />} disabled={!unread} onClick={() => run(onMarkRead)} />
        {levels.map(({ level, label, chosen, disabled }) => (
          <ListRow
            key={level}
            primary={label}
            leading={<Icon name={ICON[level]} />}
            trailing={chosen ? <Icon name="Check" /> : undefined}
            trailingLabel={chosen ? 'selected' : undefined}
            disabled={disabled}
            onClick={() => run(() => onChoose(level))}
          />
        ))}
      </Stack>
    </Sheet>
  );
}

export interface ChannelActionsTarget {
  channelId: string;
  name: string;
  request: RowActionsRequest;
}

/** The connected actions of one channel: mounted once they were asked for. */
export function ChannelActions({ target, open, onClose }: { target: ChannelActionsTarget; open: boolean; onClose(): void }): JSX.Element {
  const { channelId, name, request } = target;
  const toasts = useToasts();
  const touch = useTouchFirst(useWidthRange());
  const notifications = useChannelNotifications(channelId);
  const { unread, mentions } = useChannelUnread(channelId);
  const queryClient = useQueryClient();
  return (
    <ChannelActionsView
      open={open}
      name={name}
      request={request}
      touch={touch}
      unread={unread > 0 || mentions > 0}
      notifications={notifications}
      onMarkRead={() => {
        markConversationRead(queryClient, 'channel', channelId).catch(() => {
          // The counts were cleared ahead of the request: read the server's again.
          void queryClient.invalidateQueries({ queryKey: readReceiptsControllerGetUnreadCountsQueryKey() });
          toasts.show({ tone: 'danger', message: "Couldn't mark the channel as read" });
        });
      }}
      onChoose={(choice) => {
        notifications.setChoice(choice).catch(() => toasts.show({ tone: 'danger', message: "Couldn't change the notification level" }));
      }}
      onClose={onClose}
    />
  );
}
