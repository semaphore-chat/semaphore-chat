/**
 * A member row's actions: View profile and Message, then what the reader may do to them (`moderationEntries`). A kit
 * Menu at the cursor (or beside the row for the keyboard); a Sheet where the device is touch-first, as a channel
 * row's actions are. Your own row has only View profile.
 */
import type { JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Icon, ListRow, Menu, Sheet, Stack, useToasts, useWidthRange, type MenuEntry, type RowActionsRequest } from '../../../../kit';
import { dmConversationPath } from '../../../../data/inbox';
import { useMemberModeration, type MemberModeration } from '../../../../data/memberModeration';
import { useStartConversation } from '../../../../data/profile';
import { useTouchFirst } from '../../../../data/touchFirst';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { moderationEntries, type ModerationEntry } from './moderationEntries';
import { useModerationRequest, type ModerationKind } from './moderationRequest';

export interface PersonActionsViewProps {
  open: boolean;
  name: string;
  /** How they were asked for: where the Menu opens. */
  request: RowActionsRequest;
  /** A Sheet, not a Menu. */
  touch: boolean;
  onViewProfile?(): void;
  /** Absent for yourself. */
  onMessage?(): void;
  moderation: MemberModeration;
  onModerate(kind: ModerationKind): void;
  onClose(): void;
}

export function PersonActionsView({
  open,
  name,
  request,
  touch,
  onViewProfile,
  onMessage,
  moderation,
  onModerate,
  onClose,
}: PersonActionsViewProps): JSX.Element {
  const basic: ModerationEntry[] = [
    ...(onViewProfile ? [{ id: 'profile', label: 'View profile', icon: 'User' as const, onSelect: onViewProfile }] : []),
    ...(onMessage ? [{ id: 'message', label: 'Message', icon: 'MessageSquare' as const, onSelect: onMessage }] : []),
  ];
  const actions = moderationEntries(moderation, onModerate);
  const label = `Options for ${name}`;

  if (!touch) {
    const items: MenuEntry[] = [...basic, ...(actions.length > 0 ? [{ id: 'divider', divider: true as const }, ...actions] : [])];
    return (
      <Menu
        open={open}
        anchor={request.anchor}
        point={request.via === 'keyboard' ? undefined : { x: request.x, y: request.y }}
        onClose={onClose}
        label={label}
        items={items}
      />
    );
  }

  return (
    <Sheet open={open} onClose={onClose} title={name} opener={request.anchor}>
      <Stack gap="xs">
        {[...basic, ...actions].map((entry) => (
          <ListRow
            key={entry.id}
            primary={entry.label}
            leading={entry.icon ? <Icon name={entry.icon} tone={entry.tone === 'danger' ? 'danger' : undefined} /> : undefined}
            disabled={entry.disabled}
            onClick={() => {
              onClose();
              entry.onSelect();
            }}
          />
        ))}
      </Stack>
    </Sheet>
  );
}

export interface PersonActionsTarget {
  userId: string;
  name: string;
  request: RowActionsRequest;
  /** The community the row was in as they were asked for; null in a DM group: no moderation there. */
  communityId: string | null;
}

export interface PersonActionsProps {
  target: PersonActionsTarget;
  open: boolean;
  onOpenProfile?(userId: string): void;
  onClose(): void;
}

export function PersonActions({ target, open, onOpenProfile, onClose }: PersonActionsProps): JSX.Element {
  const { userId, name, request, communityId } = target;
  const touch = useTouchFirst(useWidthRange());
  const navigate = useNavigate();
  const toasts = useToasts();
  const { user } = useCurrentUser();
  const own = user?.id === userId;
  const { start } = useStartConversation();
  const moderate = useModerationRequest();
  const moderation = useMemberModeration(moderate === null ? null : communityId, userId, open);
  return (
    <PersonActionsView
      open={open}
      name={name}
      request={request}
      touch={touch}
      onViewProfile={onOpenProfile ? () => onOpenProfile(userId) : undefined}
      onMessage={
        own
          ? undefined
          : () => {
              start(userId).then(
                (id) => void navigate(dmConversationPath(id)),
                () => toasts.show({ id: 'profile-message', tone: 'danger', message: "Couldn't open the conversation. Try again." }),
              );
            }
      }
      moderation={moderation}
      onModerate={(kind) => {
        if (communityId !== null) moderate?.({ kind, communityId, userId, name });
      }}
      onClose={onClose}
    />
  );
}
