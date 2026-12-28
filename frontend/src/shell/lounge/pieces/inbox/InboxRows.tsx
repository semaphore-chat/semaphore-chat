/**
 * The inbox's rows (design "Left island, inbox"; the Inbox mock-up): a conversation (who, the last message, the
 * the time, an unread count) and a mention ("aiko in #general", the message, the time, an @ while unread). Both are
 * links: a conversation to its route, a mention to the channel's chat with the message jumped to. Each row's
 * accessible name carries what its trailing slot shows ("gracie, 2 unread, online"). The conversation open beside
 * the list is the current row (`aria-current`).
 *
 * Memoised: a presence or unread change re-renders the row it touched.
 */
import { memo, type JSX, type ReactNode } from 'react';
import {
  Avatar,
  AvatarStack,
  Badge,
  Icon,
  IconButton,
  ListRow,
  Stack,
  Text,
  personColour,
  type RowActionsRequest,
  type RowFocus,
} from '../../../../kit';
import type { DmConversation, InboxMention } from '../../../../data/inbox';
import { inboxTime } from '../../../../data/inbox';
import type { UserPresence } from '../../../../data/presence';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { sameRowFocus } from '../sameRowFocus';
import { dmTrailingLabel, newMessages } from './inboxModel';

interface RowBase {
  /** None: a mention whose notification names no channel (a plain row). */
  href?: string;
  focus: RowFocus;
  marker: (element: HTMLElement | null) => void;
  /** For the time; tests and stories pin it. */
  now: number;
  busy?: boolean;
  /** The conversation open beside the list (its own route): the row is the current one. */
  selected?: boolean;
}

function Trailing({ time, children }: { time: string; children?: ReactNode }): JSX.Element {
  return (
    <Stack direction="row" gap="xs">
      <Text variant="meta" tone="secondary">
        {time}
      </Text>
      {children}
    </Stack>
  );
}

function PersonAvatar({ person, presence }: { person: { id: string; name: string; avatarFileId: string | null }; presence?: UserPresence }) {
  const { blobUrl } = useAuthenticatedImage(person.avatarFileId);
  return <Avatar decorative name={person.name} src={blobUrl ?? undefined} colour={personColour(person.id)} presence={presence} />;
}

interface DmRowProps extends RowBase {
  dm: DmConversation;
}

function DmRowView({ dm, href, focus, marker, now, busy = false, selected = false }: DmRowProps): JSX.Element {
  const first = dm.people[0];
  const leading =
    dm.isGroup || first === undefined ? (
      // Beside its own name: hidden from assistive technology, as a decorative Avatar is.
      <span aria-hidden="true">
        <AvatarStack max={2} size="sm" people={dm.people.map((person) => ({ name: person.name, colour: personColour(person.id) }))} />
      </span>
    ) : (
      <PersonAvatar person={first} presence={dm.presence ?? undefined} />
    );
  return (
    <ListRow
      ref={marker}
      size="lg"
      primary={dm.name ?? 'Conversation'}
      secondary={
        dm.encrypted ? (
          <>
            <Icon name="MessageSquareLock" size="sm" /> {dm.preview ?? 'No messages yet'}
          </>
        ) : (
          (dm.preview ?? 'No messages yet')
        )
      }
      unread={dm.unread > 0}
      selected={selected}
      leading={leading}
      trailing={
        <Trailing time={dm.preview === null ? '' : inboxTime(dm.at, new Date(now))}>
          {dm.inCall && <Icon name="Volume2" size="sm" tip="In a call" />}
          {dm.unread > 0 && <Badge count={dm.unread} tone="danger" label={newMessages(dm.unread)} />}
        </Trailing>
      }
      trailingLabel={dmTrailingLabel(dm)}
      href={href}
      focus={focus}
      busy={busy}
    />
  );
}

export const DmRow = memo(
  DmRowView,
  (a, b) =>
    a.dm === b.dm &&
    a.href === b.href &&
    a.marker === b.marker &&
    a.now === b.now &&
    a.busy === b.busy &&
    a.selected === b.selected &&
    sameRowFocus(a.focus, b.focus),
);

export type MentionAction = 'read' | 'dismiss';

interface MentionRowProps extends RowBase {
  mention: InboxMention;
  /** Not touch-first: the row's actions show on hover and focus, over the time. */
  pointer?: boolean;
  onAction?(id: string, action: MentionAction): void;
  /** A long press, right-click or Shift+F10: the actions as a Sheet or a Menu. */
  onOpenActions?(id: string, request: RowActionsRequest): void;
}

function MentionRowView({ mention, href, focus, marker, now, busy = false, pointer = false, onAction, onOpenActions }: MentionRowProps): JSX.Element {
  const unread = !mention.read;
  return (
    <ListRow
      ref={marker}
      size="lg"
      primary={mention.title}
      secondary={mention.preview}
      unread={unread}
      leading={
        mention.author === null ? <Avatar decorative name="Someone" /> : <PersonAvatar person={mention.author} />
      }
      trailing={
        <Trailing time={inboxTime(mention.at, new Date(now))}>
          {unread && mention.isMention && <Icon name="AtSign" size="sm" tone="accent" tip="Mentioned you" />}
        </Trailing>
      }
      hoverTrailing={
        pointer && onAction !== undefined ? (
          <>
            {unread && <IconButton size="sm" variant="ghost" icon="Check" label="Mark as read" onClick={() => onAction(mention.id, 'read')} />}
            <IconButton size="sm" variant="ghost" icon="X" label="Dismiss" onClick={() => onAction(mention.id, 'dismiss')} />
          </>
        ) : undefined
      }
      hoverReplaces
      onOpenActions={onOpenActions && ((request) => onOpenActions(mention.id, request))}
      href={href}
      focus={focus}
      busy={busy}
    />
  );
}

export const MentionRow = memo(
  MentionRowView,
  (a, b) =>
    a.mention === b.mention &&
    a.href === b.href &&
    a.marker === b.marker &&
    a.now === b.now &&
    a.busy === b.busy &&
    a.selected === b.selected &&
    a.pointer === b.pointer &&
    a.onAction === b.onAction &&
    a.onOpenActions === b.onOpenActions &&
    sameRowFocus(a.focus, b.focus),
);
