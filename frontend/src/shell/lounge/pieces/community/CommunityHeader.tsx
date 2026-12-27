/**
 * The community's header at the top of the left island (design §3.3): avatar, name and "N online",
 * on a Card as in the mock-ups. While the members are not on screen beside the list (a phone, compact, or
 * wide with the island closed) and the frame can show them, "N online" is a text Button that opens them
 * ("12 online, show members"; "Members" with no count); with the members island shown it is plain text. When the user may do something to the community, a menu button at
 * its end opens a Menu of exactly those actions: "Mark all as read" (off with nothing unread), "Entrance sound" for every member, "Community settings" when any of its sections is the user's to
 * manage (`useCommunitySettingsAccess`), and "Leave community" (danger, last, after a divider) for every member. With
 * no action (the community is not the user's) there is no button at all: the header is a plain heading.
 */
import { useRef, useState, type JSX } from 'react';
import { Avatar, Button, Card, IconButton, Menu, Skeleton, Stack, Text, type MenuEntry } from '../../../../kit';
import { MARK_ALL_READ_LABEL } from '../../../../hooks/useMarkCommunityRead';
import { ENTRANCE_TITLE } from '../../../../data/entranceSound';
import { aroundLine, membersButtonText } from './lines';

export type CommunityAction = 'markRead' | 'entrance' | 'settings' | 'leave';

export interface CommunityHeaderProps {
  /** Null while the community loads. */
  name: string | null;
  src?: string;
  /** Online members in the whole community; null when no source knows it (no number then). */
  aroundCount: number | null;
  /** What the user may do here (from `useCommunitySettingsAccess`), in menu order. */
  actions: readonly CommunityAction[];
  /** Something in the community is unread: "Mark all as read" is off without. */
  unread?: boolean;
  onAction(action: CommunityAction): void;
  /** Opens the members (the frame's right content: the Sheet below wide, the island at wide). None: no button. */
  onShowMembers?: () => void;
  /** The members island is on screen beside the list: "N online" stays plain text. */
  membersShown?: boolean;
}

const ACTION_LABEL: Record<CommunityAction, { label: string; icon: 'Check' | 'Music' | 'Settings' | 'LogOut'; tone?: 'danger' }> = {
  markRead: { label: MARK_ALL_READ_LABEL, icon: 'Check' },
  entrance: { label: ENTRANCE_TITLE, icon: 'Music' },
  settings: { label: 'Community settings', icon: 'Settings' },
  leave: { label: 'Leave community', icon: 'LogOut', tone: 'danger' },
};

export function CommunityHeader({
  name,
  src,
  aroundCount,
  actions,
  unread = false,
  onAction,
  onShowMembers,
  membersShown = false,
}: CommunityHeaderProps): JSX.Element {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const line = aroundLine(aroundCount);

  if (name === null) {
    return (
      <Card>
        <Stack direction="row" gap="md">
          <Skeleton shape="circle" size="lg" />
          <Stack gap="xs" fill>
            <Skeleton shape="text" lines={2} />
          </Stack>
        </Stack>
      </Card>
    );
  }

  const items: MenuEntry[] = actions.flatMap((action, index): MenuEntry[] => {
    const { label, icon, tone } = ACTION_LABEL[action];
    const item: MenuEntry = {
      id: action,
      label,
      icon,
      ...(action === 'markRead' && { disabled: !unread }),
      ...(tone !== undefined && { tone }),
      onSelect: () => {
        setOpen(false);
        onAction(action);
      },
    };
    // The danger item stands apart from the others.
    return tone === 'danger' && index > 0 ? [{ id: `${action}-divider`, divider: true }, item] : [item];
  });

  return (
    <Card>
      <Stack direction="row" gap="md">
        <Avatar decorative name={name} src={src} shape="rounded" size="lg" />
        <Stack gap="xs" fill>
          <Text variant="title" as="h2" truncate>
            {name}
          </Text>
          {onShowMembers !== undefined && !membersShown ? (
            <div>
              <Button variant="text" size="sm" aria-label={membersButtonText(aroundCount).label} onClick={onShowMembers}>
                {membersButtonText(aroundCount).text}
              </Button>
            </div>
          ) : (
            line !== null && (
              <Text variant="meta" tone="secondary" truncate>
                {line}
              </Text>
            )
          )}
        </Stack>
        {items.length > 0 && (
          <>
            <IconButton
              ref={button}
              icon="ChevronDown"
              label={`${name}, community menu`}
              variant="soft"
              size="sm"
              aria-haspopup="menu"
              aria-expanded={open}
              onClick={() => setOpen((was) => !was)}
            />
            <Menu
              open={open}
              anchor={button.current}
              onClose={() => setOpen(false)}
              label={`${name} menu`}
              items={items}
              placement="bottom-end"
            />
          </>
        )}
      </Stack>
    </Card>
  );
}
