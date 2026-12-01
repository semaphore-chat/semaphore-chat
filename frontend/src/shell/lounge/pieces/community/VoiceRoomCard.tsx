/**
 * A voice room in the left island (design §3.3): a plain Card whose name is a link to the room's stage
 * (a ListRow: the kit's link row), who is in it (an AvatarStack, and their names), and Join or Leave.
 * The room you are in wears the accent outline ("You're here") and shows who is talking; speaking is
 * only known in your own room. Joining opens the room's stage (design PA-2): the card's Join starts the
 * join and goes there at once, so the stage shows the join and then the call; the name goes there
 * without joining, to look at the pre-join or return to your room.
 *
 * A clickable Card cannot hold a second control (the guide), so the card is plain. Join is offered only
 * when the classic pre-join screen would offer it (`useChannelPermissions(...).can('connect')`).
 */
import { memo, useCallback, useMemo, type JSX } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { AvatarStack, Button, Card, Icon, IconButton, ListRow, Pill, Stack, Text, personColour, useWidthRange } from '../../../../kit';
import type { Channel } from '../../../../types/channel.type';
import { useVoiceRoomPeople, useJoinVoiceRoom } from '../../../../data/voiceRoom';
import { getPendingVoiceJoin, usePendingVoiceJoin } from '../../../../data/voiceJoin';
import { useChannelPermissions } from '../../../../hooks/useChannelPermissions';
import { useVoiceConnection } from '../../../../hooks/useVoiceConnection';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { peopleLine, talkingLine } from './lines';

/** The room's stage: the channel route the name link and Join open. */
function roomRoute(communityId: string, channelId: string): string {
  return `/community/${communityId}/channel/${channelId}`;
}

export interface VoiceRoomPersonView {
  id: string;
  name: string;
  src?: string;
}

export interface VoiceRoomCardProps {
  name: string;
  /** The room's stage, as a link href (`#/community/:communityId/channel/:roomId`). */
  href: string;
  people: readonly VoiceRoomPersonView[];
  /** Your user id, to say "You" (null before your profile loads). */
  youId: string | null;
  /** Who is talking; empty outside your own room. */
  speaking: ReadonlySet<string>;
  youAreHere: boolean;
  /** Join is allowed here (the classic pre-join rule). */
  canJoin: boolean;
  /** Your join to this room is running. */
  joining: boolean;
  onJoin(): void;
  onLeave(): void;
  /** Opens the channel editor (someone with `UPDATE_CHANNEL`): a gear on hover or focus, as Discord's. */
  onEdit?(): void;
}

function VoiceRoomCardView({
  name,
  href,
  people,
  youId,
  speaking,
  youAreHere,
  canJoin,
  joining,
  onJoin,
  onLeave,
  onEdit,
}: VoiceRoomCardProps): JSX.Element {
  // A touch-sized button on a phone; the column's compact rows elsewhere.
  const size = useWidthRange() === 'phone' ? 'md' : 'sm';
  const talking = youAreHere ? talkingLine(people, speaking, youId) : null;
  const stack = people.map((p) => ({
    name: p.name,
    src: p.src,
    colour: personColour(p.id),
    speaking: youAreHere && speaking.has(p.id),
  }));

  let action: JSX.Element | null = null;
  if (youAreHere) {
    action = (
      <Button variant="soft" size={size} onClick={onLeave} aria-label={`Leave ${name}`}>
        Leave
      </Button>
    );
  } else if (canJoin) {
    action = (
      <Button variant="soft" size={size} onClick={onJoin} loading={joining} aria-label={`Join ${name}`}>
        Join
      </Button>
    );
  }

  return (
    <Card selected={youAreHere}>
      <ListRow
        strong
        primary={name}
        href={href}
        leading={<Icon name="Volume2" tone="secondary" />}
        trailing={action}
        hoverTrailing={onEdit && <IconButton icon="Settings" label={`Edit ${name}`} size="sm" onClick={onEdit} />}
      />
      {youAreHere && (
        <Stack direction="row" gap="sm">
          <Pill tone="accent" size="sm">
            You're here
          </Pill>
        </Stack>
      )}
      {people.length > 0 ? (
        <Stack direction="row" gap="sm">
          <AvatarStack people={stack} size="sm" />
          <Stack gap="xs" fill>
            <Text variant="meta" tone="secondary" truncate>
              {peopleLine(people, youId, youAreHere)}
            </Text>
            {talking && (
              <Text variant="meta" tone="accent" truncate>
                {talking}
              </Text>
            )}
          </Stack>
        </Stack>
      ) : (
        <Text variant="meta" tone="secondary">
          Nobody here
        </Text>
      )}
      {!youAreHere && !canJoin && (
        <Text variant="meta" tone="dim">
          You can't join this room
        </Text>
      )}
    </Card>
  );
}

/** The first three people's pictures (the stack shows three): a fixed number of hooks. */
function useStackSources(people: readonly { avatarFileId: string | null }[]): (string | undefined)[] {
  const a = useAuthenticatedImage(people[0]?.avatarFileId ?? null).blobUrl ?? undefined;
  const b = useAuthenticatedImage(people[1]?.avatarFileId ?? null).blobUrl ?? undefined;
  const c = useAuthenticatedImage(people[2]?.avatarFileId ?? null).blobUrl ?? undefined;
  return [a, b, c];
}

/**
 * Memoised: during a call each speaking change reaches every room's hook, but only your own room's props change
 * (people, speaking and the callbacks keep their identity elsewhere), so only that card renders again.
 */
export const VoiceRoomCard = memo(VoiceRoomCardView);

export interface VoiceRoomCardConnectedProps {
  room: Channel;
  communityId: string;
  /** Opens the editor on this room; absent: no gear (no `UPDATE_CHANNEL`). Keep it stable. */
  onEdit?(room: Channel): void;
}

/** A room card with live presence, permissions and the shared join. */
export function VoiceRoomCardConnected({ room, communityId, onEdit }: VoiceRoomCardConnectedProps): JSX.Element {
  const { people, speaking, youAreHere } = useVoiceRoomPeople(room);
  const { can } = useChannelPermissions(communityId, room.id);
  const join = useJoinVoiceRoom();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const { state, actions } = useVoiceConnection();
  const { user } = useCurrentUser();
  const pendingJoin = usePendingVoiceJoin();
  const [a, b, c] = useStackSources(people);

  const joining = pendingJoin === room.id || (state.isConnecting && state.currentChannelId === room.id);
  const route = roomRoute(communityId, room.id);

  // The card's Join joins and opens the room's stage in the same press: the stage then shows the join
  // (its pending join) and, on a failure, its pre-join with the call slot's notice. A second press is
  // 'busy' in the shared join. A join already running for another room does nothing here: this press
  // neither joins nor moves you. On the room's own route, arrive is a replace, not a duplicate entry.
  const onJoin = useCallback(() => {
    const pending = getPendingVoiceJoin();
    if (pending !== null && pending !== room.id) return;
    void join(room, communityId);
    navigate(route, { replace: pathname === route });
  }, [join, room, communityId, route, pathname, navigate]);

  const shown = useMemo(
    () => people.map((p, i) => ({ id: p.id, name: p.name, src: [a, b, c][i] })),
    [people, a, b, c],
  );
  const { leaveVoiceChannel } = actions;
  const onLeave = useCallback(() => leaveVoiceChannel(), [leaveVoiceChannel]);
  const editRoom = useCallback(() => onEdit?.(room), [onEdit, room]);

  return (
    <VoiceRoomCard
      name={room.name}
      href={`#${roomRoute(communityId, room.id)}`}
      people={shown}
      youId={user?.id ?? null}
      speaking={speaking}
      youAreHere={youAreHere}
      canJoin={can('connect')}
      joining={joining}
      onJoin={onJoin}
      onLeave={onLeave}
      onEdit={onEdit ? editRoom : undefined}
    />
  );
}
