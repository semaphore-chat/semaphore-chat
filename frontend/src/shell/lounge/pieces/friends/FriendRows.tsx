/**
 * The Friends page's rows (the Friends mock-up): a friend (avatar with the presence dot, name, their line, Message and
 * More), a request (Incoming: Accept and Decline; Sent: Cancel), a blocked person (Unblock), and an Add friend match
 * with where you stand with them (Send request, Request sent, Accept, Friends, Blocked).
 *
 * A friend row opens the conversation, as Discord's does; every other row is plain and acts through its buttons. On a
 * phone and a tablet the buttons are the 44 px touch size.
 */
import { useRef, useState, type JSX } from 'react';
import { Avatar, Button, Icon, IconButton, ListRow, Menu, Stack, Text, personColour, useWidthRange, type RowFocus } from '../../../../kit';
import type { Friend, FriendMatch, FriendPerson, FriendRequest } from '../../../../data/friends';
import { requestWhen } from '../../../../data/friends';
import { presenceWord, type UserPresence } from '../../../../data/presence';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { friendLine } from './friendsModel';

export function PersonAvatar({ person, presence }: { person: FriendPerson; presence?: UserPresence }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(person.avatarFileId);
  return <Avatar decorative name={person.name} src={blobUrl ?? undefined} colour={personColour(person.id)} presence={presence} />;
}

/** The trailing buttons' size: the touch size below wide. */
function useButtonSize(): 'sm' | 'md' {
  return useWidthRange() === 'wide' ? 'sm' : 'md';
}

export interface FriendRowProps {
  friend: Friend;
  now: number;
  focus?: RowFocus;
  busy?: boolean;
  onMessage(friend: Friend): void;
  onProfile(friend: Friend): void;
  onRemove(friend: Friend): void;
  onBlock(friend: Friend): void;
}

export function FriendRow({ friend, now, focus, busy = false, onMessage, onProfile, onRemove, onBlock }: FriendRowProps): JSX.Element {
  const size = useButtonSize();
  const more = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  return (
    <>
      <ListRow
        size="lg"
        strong
        primary={friend.name}
        secondary={friendLine(friend, now)}
        leading={<PersonAvatar person={friend} presence={friend.presence} />}
        label={`Message ${friend.name}`}
        trailingLabel={presenceWord(friend.presence)}
        onClick={() => onMessage(friend)}
        focus={focus}
        busy={busy}
        trailing={
          <Stack direction="row" gap="sm">
            <IconButton icon="MessageSquare" label={`Message ${friend.name}`} variant="soft" size={size} onClick={() => onMessage(friend)} />
            <IconButton ref={more} icon="Ellipsis" label={`More for ${friend.name}`} variant="soft" size={size} onClick={() => setOpen(true)} />
          </Stack>
        }
      />
      <Menu
        open={open}
        anchor={more.current}
        onClose={() => setOpen(false)}
        label={`More for ${friend.name}`}
        placement="bottom-end"
        items={[
          { id: 'profile', label: 'View profile', icon: 'User', onSelect: () => onProfile(friend) },
          { id: 'divider', divider: true },
          { id: 'remove', label: 'Remove friend', icon: 'UserMinus', tone: 'danger', onSelect: () => onRemove(friend) },
          { id: 'block', label: 'Block', icon: 'Ban', tone: 'danger', onSelect: () => onBlock(friend) },
        ]}
      />
    </>
  );
}

export interface RequestRowProps {
  request: FriendRequest;
  direction: 'incoming' | 'sent';
  /** "moss.social": the instance the request lives on. */
  instance: string;
  now: number;
  busy?: boolean;
  onAccept?(request: FriendRequest): void;
  onDecline?(request: FriendRequest): void;
  onCancel?(request: FriendRequest): void;
}

export function RequestRow({ request, direction, instance, now, busy = false, onAccept, onDecline, onCancel }: RequestRowProps): JSX.Element {
  const size = useButtonSize();
  const name = request.person.name;
  return (
    <ListRow
      size="lg"
      strong
      primary={name}
      secondary={`${instance} · ${requestWhen(request.at, now)}`}
      leading={<PersonAvatar person={request.person} />}
      busy={busy}
      trailing={
        direction === 'incoming' ? (
          <Stack direction="row" gap="sm">
            <IconButton icon="Check" label={`Accept ${name}`} variant="soft" size={size} disabled={busy} onClick={() => onAccept?.(request)} />
            <IconButton icon="X" label={`Decline ${name}`} variant="soft" size={size} disabled={busy} onClick={() => onDecline?.(request)} />
          </Stack>
        ) : (
          <IconButton icon="X" label={`Cancel the request to ${name}`} variant="soft" size={size} disabled={busy} onClick={() => onCancel?.(request)} />
        )
      }
    />
  );
}

export interface BlockedRowProps {
  person: FriendPerson;
  busy?: boolean;
  onUnblock(person: FriendPerson): void;
}

export function BlockedRow({ person, busy = false, onUnblock }: BlockedRowProps): JSX.Element {
  const size = useButtonSize();
  return (
    <ListRow
      size="lg"
      strong
      primary={person.name}
      secondary={`@${person.username}`}
      leading={<PersonAvatar person={person} />}
      busy={busy}
      trailing={
        <Button variant="soft" size={size} disabled={busy} aria-label={`Unblock ${person.name}`} onClick={() => onUnblock(person)}>
          Unblock
        </Button>
      }
    />
  );
}

export interface MatchRowProps {
  match: FriendMatch;
  busy?: boolean;
  onSend(match: FriendMatch): void;
  onAccept(match: FriendMatch): void;
}

function Settled({ icon, children, positive = false }: { icon?: 'Check'; children: string; positive?: boolean }): JSX.Element {
  return (
    <Stack direction="row" gap="xs">
      {icon !== undefined && <Icon name={icon} size="sm" tone={positive ? 'positive' : 'secondary'} />}
      <Text variant="meta" tone="secondary">
        {children}
      </Text>
    </Stack>
  );
}

export function MatchRow({ match, busy = false, onSend, onAccept }: MatchRowProps): JSX.Element {
  const phone = useWidthRange() === 'phone';
  const size = useButtonSize();
  const { person, relationship } = match;
  let trailing: JSX.Element;
  if (relationship === 'none') {
    trailing = (
      <Button variant="primary" size={size} loading={busy} aria-label={`Send request to ${person.name}`} onClick={() => onSend(match)}>
        {phone ? 'Send' : 'Send request'}
      </Button>
    );
  } else if (relationship === 'received') {
    trailing = (
      <Button
        variant="soft"
        size={size}
        loading={busy}
        startIcon={<Icon name="Check" size="sm" />}
        aria-label={`Accept ${person.name}`}
        onClick={() => onAccept(match)}
      >
        Accept
      </Button>
    );
  } else if (relationship === 'sent') {
    trailing = (
      <Settled icon="Check" positive>
        {phone ? 'Sent' : 'Request sent'}
      </Settled>
    );
  } else {
    trailing = <Settled>{relationship === 'friends' ? 'Friends' : 'Blocked'}</Settled>;
  }
  return (
    <ListRow
      size="lg"
      strong
      primary={person.name}
      secondary={relationship === 'received' ? 'Sent you a request' : `@${person.username}`}
      leading={<PersonAvatar person={person} />}
      trailing={trailing}
    />
  );
}
