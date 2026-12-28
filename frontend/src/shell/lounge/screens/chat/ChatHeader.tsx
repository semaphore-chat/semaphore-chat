/**
 * The chat's header (design §3 PR 10c, B6): Back to the community (a phone only: at compact and wide the community's
 * list is beside the chat), the channel's name as the screen's heading (a lock when it is private), Members (at wide a
 * toggle for the members island beside the list, pressed while it shows), and More with Search (a phone: the old
 * shell's search screen, owner default Q4; compact and wide: the search panel, PR 10e), and Pinned messages with their count (PR 10d-B),
 * and Notifications (PR 10e): the channel's notification level, a second menu of the levels from the same button.
 */
import { useRef, useState, type JSX, type ReactNode, type RefObject } from 'react';
import { Icon, IconButton, Menu, Skeleton, Stack, Text, useToasts, type MenuEntry } from '../../../../kit';
import { CHANNEL_LEVEL_TEXT, type ChannelLevelChoice, type ChannelNotifications } from '../../../../data/channelNotifications';

export interface ChatHeaderProps {
  /** "# lobby", or a conversation's name; null while it loads. */
  title: string | null;
  /** A line under the title ("Online", "5 members"); omitted when there is none. */
  subtitle?: string;
  /** Before the title: a conversation's avatar. */
  leading?: ReactNode;
  isPrivate: boolean;
  /** Something about the conversation, after its name ("Encrypted"). */
  mark?: ReactNode;
  /** Back out of the conversation; undefined: no Back (compact and wide, where the list is on screen). */
  onBack?: () => void;
  /** Back's accessible name: what it goes back to ("Back to the community"). */
  backLabel?: string;
  /** Opens the members (or, with `membersShown`, hides the island); undefined: no Members button. */
  onShowMembers?: () => void;
  /** That button's name: "Members" (default), or "Details" for a conversation's profile/member island. */
  membersLabel?: string;
  /** The members island is shown beside the list (wide): the button is pressed and hides it. */
  membersShown?: boolean;
  /** The More menu's Search; undefined: no More menu (a voice channel has nothing to search). */
  onSearch?: () => void;
  /** The More menu's Pinned messages; `opener` is the More button (focus returns there when the list closes). */
  onShowPinned?: (opener: HTMLElement | null) => void;
  /** How many messages are pinned, for the menu's label. */
  pinnedCount?: number;
  /** The channel's notification level; undefined: no Notifications in the menu. */
  notifications?: ChannelNotifications;
  /** The More button, for the screen (the search panel gives focus back to it when it closes). */
  moreRef?: RefObject<HTMLButtonElement | null>;
  /** Screen-specific controls after the title, before Members: a conversation's call button. */
  actions?: ReactNode;
}

const LEVELS: ChannelLevelChoice[] = ['all', 'mentions', 'none', 'default'];

export function ChatHeader({
  title,
  subtitle,
  leading,
  isPrivate,
  mark,
  onBack,
  backLabel = 'Back to the community',
  onShowMembers,
  membersLabel = 'Members',
  membersShown,
  onSearch,
  onShowPinned,
  pinnedCount,
  notifications,
  moreRef,
  actions,
}: ChatHeaderProps): JSX.Element {
  const [open, setOpen] = useState(false);
  const [levelsOpen, setLevelsOpen] = useState(false);
  const ownMore = useRef<HTMLButtonElement>(null);
  const more = moreRef ?? ownMore;
  const toasts = useToasts();
  const levelItems: MenuEntry[] =
    notifications === undefined
      ? []
      : LEVELS.map((level) => ({
          id: level,
          label: level === 'default' ? `Default (${CHANNEL_LEVEL_TEXT[notifications.defaultLevel]})` : CHANNEL_LEVEL_TEXT[level],
          checked: notifications.choice === level,
          disabled: notifications.busy,
          onSelect: () => {
            setLevelsOpen(false);
            notifications.setChoice(level).catch(() => toasts.show({ tone: 'danger', message: "Couldn't change the notification level" }));
          },
        }));
  const items: MenuEntry[] = [
    {
      id: 'search',
      label: 'Search messages',
      icon: 'Search',
      onSelect: () => {
        setOpen(false);
        onSearch?.();
      },
    },
    ...(onShowPinned !== undefined
      ? [
          {
            id: 'pinned',
            label: pinnedCount ? `Pinned messages (${pinnedCount})` : 'Pinned messages',
            icon: 'Pin' as const,
            onSelect: () => {
              setOpen(false);
              onShowPinned(more.current);
            },
          },
        ]
      : []),
    ...(notifications !== undefined
      ? [
          {
            id: 'notifications',
            label: `Notifications: ${CHANNEL_LEVEL_TEXT[notifications.effective]}${notifications.choice === 'default' ? ' (default)' : ''}`,
            icon: notifications.effective === 'none' ? ('BellOff' as const) : ('Bell' as const),
            disabled: notifications.loading,
            onSelect: () => {
              setOpen(false);
              // The levels open from the same button once this menu has closed and given focus back to it.
              requestAnimationFrame(() => setLevelsOpen(true));
            },
          },
        ]
      : []),
  ];
  return (
    <Stack direction="row" gap="sm">
      {onBack !== undefined && <IconButton icon="ArrowLeft" label={backLabel} variant="ghost" onClick={onBack} />}
      <Stack direction="row" gap="sm" fill>
        {leading}
        <Stack gap="xs" fill>
          {title === null ? (
            <Skeleton shape="text" />
          ) : (
            <Text variant="title" as="h1" truncate>
              {title}
            </Text>
          )}
          {subtitle !== undefined && (
            <Text variant="meta" tone="secondary" truncate>
              {subtitle}
            </Text>
          )}
        </Stack>
        {isPrivate && <Icon name="Lock" size="sm" tone="secondary" label="Private channel" />}
        {mark}
      </Stack>
      {actions}
      {onShowMembers !== undefined && (
        <IconButton
          icon="Users"
          label={membersLabel}
          variant="ghost"
          selected={membersShown === undefined ? undefined : membersShown}
          onClick={onShowMembers}
        />
      )}
      {onSearch !== undefined && (
        <>
          <IconButton
            ref={more}
            icon="Ellipsis"
            label="More"
            variant="ghost"
            aria-haspopup="menu"
            aria-expanded={open}
            onClick={() => setOpen((was) => !was)}
          />
          <Menu open={open} anchor={more.current} onClose={() => setOpen(false)} label="Channel menu" items={items} placement="bottom-end" />
          {notifications !== undefined && (
            <Menu
              open={levelsOpen}
              anchor={more.current}
              onClose={() => setLevelsOpen(false)}
              label={title === null ? 'Notifications for this channel' : `Notifications for ${title}`}
              items={levelItems}
              placement="bottom-end"
            />
          )}
        </>
      )}
    </Stack>
  );
}
