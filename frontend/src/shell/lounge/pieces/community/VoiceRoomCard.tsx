/**
 * A voice room in the left island, as the native client draws it (native `shell/lounge/voice_room.rs`): a channel
 * row like the text channels' (a speaker and the name), and under it one row per person in the room: their
 * picture, their name ("(you)" for you), and at the end Live (sharing their screen), mic off and headphones off.
 *
 * The row on screen is selected; the room you are connected to elsewhere is strong, its speaker in the positive
 * colour. A press on the row joins the room (when you aren't in it and may) and opens its stage; in the room
 * already, it only opens the stage. Leaving is the call bar's (or the stage's). Speaking rings (inside the avatar,
 * as native's) show only in the room you are connected to, the only room whose speaking is known; a speaker's row
 * also says ", talking" to assistive technology. Mic off and Live are known there only too. Deliberate divergence
 * from native: other rooms still show mic off (a moderator's mute) and headphones off from the server's presence,
 * where native shows no marks outside your own room.
 *
 * Join is offered only when `useChannelPermissions(...).can('connect')`;
 * without it the speaker is a lock and the row only opens the room.
 */
import { lazy, memo, Suspense, useCallback, useEffect, useMemo, useState, type JSX } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { InfoMark, ActionArea, Avatar, Icon, IconButton, ListRow, Pill, Spinner, Text, personColour, useKitPalette, useWidthRange, visuallyHidden, type RowActionsRequest } from '../../../../kit';
import type { Channel } from '../../../../types/channel.type';
import { replayMarkLine } from '../../../../data/replayNotice';
import { useVoiceRoomPeople, useJoinVoiceRoom } from '../../../../data/voiceRoom';
import { useRoomMarks } from '../../../../data/roomMarks';
import { getPendingVoiceJoin, usePendingVoiceJoin } from '../../../../data/voiceJoin';
import { useChannelPermissions } from '../../../../hooks/useChannelPermissions';
import { useVoiceConnection } from '../../../../hooks/useVoiceConnection';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { CloseOnRouteChange } from '../moderation/CloseOnRouteChange';

// The voice user menu loads when a person is first pressed.
const RoomUserMenu = lazy(() => import('../../screens/room/RoomUserMenu').then((m) => ({ default: m.RoomUserMenu })));

/** The room's stage: the channel route the row opens. */
function roomRoute(communityId: string, channelId: string): string {
  return `/community/${communityId}/channel/${channelId}`;
}

export interface VoiceRoomPersonView {
  id: string;
  name: string;
  /** A picture to show as it is (stories); otherwise `avatarFileId` is loaded. */
  src?: string;
  avatarFileId?: string | null;
  /** Their microphone is off (known only in your own room). */
  muted?: boolean;
  /** A moderator muted them. */
  serverMuted?: boolean;
  deafened?: boolean;
  /** Their app keeps the call's voices for a replay. */
  recordsVoices?: boolean;
  /** Sharing their screen (known only in your own room). */
  streaming?: boolean;
}

export interface VoiceRoomCardProps {
  name: string;
  people: readonly VoiceRoomPersonView[];
  /** Your user id, to say "(you)" (null before your profile loads). */
  youId: string | null;
  /** Who is talking; empty outside your own room. */
  speaking: ReadonlySet<string>;
  /** This device is in the room's call. */
  youAreHere: boolean;
  /** The room's stage is the screen on show: the selected row. */
  open: boolean;
  /** Join is allowed here. */
  canJoin: boolean;
  /** Your join to this room is running. */
  joining: boolean;
  /** Joins the room and opens its stage (a press when you aren't here and may join). */
  onJoin(): void;
  /** Opens the room's stage without joining (any other press). */
  onOpen(): void;
  /** Opens the channel editor (someone with `UPDATE_CHANNEL`): a gear on hover or focus, as Discord's. */
  onEdit?(): void;
  /** A person's row was pressed (click, right-click, long press, keys): their menu. Keep it stable. */
  onPersonActions?(person: VoiceRoomPersonView, request: RowActionsRequest): void;
}

/** A person's row: under the room's name, past the row's icon (native's `PERSON_INDENT`). */
const PERSON_INDENT = 28;
/** A person's row height (native's). */
const PERSON_ROW = 28;
/** The speaking ring's width: the kit's `border.selected` (2 px; the kit does not export its tokens to the shell). */
const RING_WIDTH = 2;

const personRowStyle = {
  display: 'flex',
  alignItems: 'center',
  gap: 8,
  minWidth: 0,
  minHeight: PERSON_ROW,
  paddingInlineStart: PERSON_INDENT,
  paddingInlineEnd: 8,
} as const;
const faceStyle = { position: 'relative', display: 'inline-flex', flexShrink: 0 } as const;
const nameStyle = { flex: '1 1 auto', minWidth: 0, display: 'flex' } as const;
const marksStyle = { display: 'inline-flex', alignItems: 'center', gap: 4, flexShrink: 0 } as const;
const markedRowStyle = { display: 'flex', alignItems: 'center', minWidth: 0 } as const;
const fillStyle = { flex: '1 1 auto', minWidth: 0 } as const;
const listStyle = { listStyle: 'none', margin: 0, padding: 0 } as const;

/**
 * The speaking ring as native draws it in a voice room's row: inside the avatar's own box (an inset ring over the
 * face), so the avatar stays 20 px and nothing round it moves.
 */
function InsetRing(): JSX.Element {
  // The ring, then a hairline gap in the island's colour inside it, so a green face still shows its ring.
  const { positive, surface } = useKitPalette();
  return (
    <span
      aria-hidden="true"
      data-room-speaking=""
      style={{ position: 'absolute', inset: 0, borderRadius: '50%', boxShadow: `inset 0 0 0 ${RING_WIDTH}px ${positive}, inset 0 0 0 ${RING_WIDTH + 1}px ${surface}`, pointerEvents: 'none' }}
    />
  );
}

interface PersonRowProps {
  person: VoiceRoomPersonView;
  you: boolean;
  speaking: boolean;
  onActions?(person: VoiceRoomPersonView, request: RowActionsRequest): void;
}

function PersonRowView({ person, you, speaking, onActions }: PersonRowProps): JSX.Element {
  const replayNote = replayMarkLine(person, you ? person.id : null);
  const loaded = useAuthenticatedImage(person.src === undefined ? (person.avatarFileId ?? null) : null).blobUrl ?? undefined;
  // Native folds a moderator's mute into the same mic-off mark.
  const micOff = person.serverMuted === true || person.muted === true;
  // A muted or deafened person shows no ring (the speaking set can lag their mute by a moment).
  const ring = speaking && !micOff && person.deafened !== true;
  const row = (
    <div style={personRowStyle}>
      <span style={faceStyle}>
        <Avatar name={person.name} src={person.src ?? loaded} colour={personColour(person.id)} size="xs" decorative />
        {ring && <InsetRing />}
      </span>
      <span style={nameStyle}>
        <Text variant="meta" tone={ring ? 'default' : 'secondary'} truncate>
          {you ? `${person.name} (you)` : person.name}
          {ring && <span style={visuallyHidden}>, talking</span>}
        </Text>
      </span>
      <span style={marksStyle}>
        {person.streaming === true && (
          <Pill tone="danger" size="sm">
            Live
          </Pill>
        )}
        {micOff && <Icon name="MicOff" size="sm" tone="secondary" label="Muted" />}
        {person.deafened === true && <Icon name="HeadphoneOff" size="sm" tone="secondary" label="Deafened" />}
      </span>
    </div>
  );
  const body = onActions ? (
    <ActionArea label={`Options for ${person.name}`} onOpenActions={(request) => onActions(person, request)}>
      {row}
    </ActionArea>
  ) : (
    row
  );
  return (
    <li data-room-person={person.id}>
      {replayNote ? (
        // Beside the row, not in it: the row is one button, and the mark is its own.
        <div style={markedRowStyle}>
          <div style={nameStyle}>
            <div style={fillStyle}>{body}</div>
          </div>
          <InfoMark icon="History" label={replayNote} />
        </div>
      ) : (
        body
      )}
    </li>
  );
}

/** Memoised: a speaking change renders only the rows whose speaking changed (each `person` keeps its identity). */
const PersonRow = memo(PersonRowView);

function VoiceRoomCardView({
  name,
  people,
  youId,
  speaking,
  youAreHere,
  open,
  canJoin,
  joining,
  onJoin,
  onOpen,
  onEdit,
  onPersonActions,
}: VoiceRoomCardProps): JSX.Element {
  // A touch-sized row on a phone; the column's compact rows elsewhere.
  const size = useWidthRange() === 'phone' ? 'md' : 'sm';
  const joins = !youAreHere && canJoin;
  const label = youAreHere ? `${name}, open the room` : joins ? `Join ${name}` : `${name}, you can't join this room`;
  // Connected but looking elsewhere: strong, the speaker in the positive colour, so the open screen stays the only pill.
  const elsewhere = youAreHere && !open;
  const icon = !youAreHere && !canJoin ? 'Lock' : 'Volume2';

  return (
    <div data-voice-room={youAreHere ? 'here' : ''}>
      <ListRow
        size={size}
        primary={name}
        label={label}
        selected={open}
        strong={elsewhere}
        leading={<Icon name={icon} tone={elsewhere ? 'positive' : undefined} tip={icon === 'Lock' ? "You can't join this room" : undefined} />}
        // Joining: a spinner, but the row still opens the room (ListRow's `busy` would ignore the press).
        trailing={joining ? <Spinner size="sm" label={`Joining ${name}`} /> : undefined}
        hoverTrailing={onEdit && <IconButton icon="Settings" label={`Edit ${name}`} size="sm" onClick={onEdit} />}
        onClick={joins ? onJoin : onOpen}
      />
      {people.length > 0 && (
        <ul style={listStyle} aria-label={`In ${name}`}>
          {people.map((person) => (
            <PersonRow key={person.id} person={person} you={person.id === youId} speaking={youAreHere && speaking.has(person.id)} onActions={onPersonActions} />
          ))}
        </ul>
      )}
    </div>
  );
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

/** A room with live presence, marks, permissions and the shared join. */
export function VoiceRoomCardConnected({ room, communityId, onEdit }: VoiceRoomCardConnectedProps): JSX.Element {
  const { people, speaking, youAreHere } = useVoiceRoomPeople(room);
  const marks = useRoomMarks(youAreHere);
  const { can } = useChannelPermissions(communityId, room.id);
  const join = useJoinVoiceRoom();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const { state } = useVoiceConnection();
  const { user } = useCurrentUser();
  const pendingJoin = usePendingVoiceJoin();

  const joining = pendingJoin === room.id || (state.isConnecting && state.currentChannelId === room.id);
  const route = roomRoute(communityId, room.id);
  const open = pathname === route;

  // The row joins and opens the room's stage in the same press: the stage then shows the join (its pending
  // join) and, on a failure, its pre-join with the call slot's notice. A repeat press on this room is 'busy' in
  // the shared join. While another room's join runs, the press only opens this room (native's guard: no second
  // join starts). On the room's own route, arrive is a replace, not a duplicate entry.
  const onJoin = useCallback(() => {
    const pending = getPendingVoiceJoin();
    if (pending === null || pending === room.id) void join(room, communityId);
    navigate(route, { replace: open });
  }, [join, room, communityId, route, open, navigate]);
  const onOpen = useCallback(() => navigate(route, { replace: open }), [navigate, route, open]);

  const shown = useMemo(
    () =>
      people.map((p) => {
        const live = marks.get(p.id);
        return {
          id: p.id,
          name: p.name,
          avatarFileId: p.avatarFileId,
          serverMuted: p.serverMuted,
          deafened: live?.deafened ?? p.deafened,
          recordsVoices: p.recordsVoices,
          muted: live?.micOff ?? false,
          streaming: live?.streaming ?? false,
        };
      }),
    [people, marks],
  );
  const editRoom = useCallback(() => onEdit?.(room), [onEdit, room]);
  // Kept after closing, so the layer can finish closing; each asking is a fresh one.
  const [menu, setMenu] = useState<{ person: VoiceRoomPersonView; request: RowActionsRequest; communityId: string; open: boolean; asked: number } | null>(null);
  const onPersonActions = useCallback(
    (person: VoiceRoomPersonView, request: RowActionsRequest) =>
      setMenu((previous) => ({ person, request, communityId, open: true, asked: (previous?.asked ?? 0) + 1 })),
    [communityId],
  );

  const closeMenu = () => setMenu((current) => current && { ...current, open: false });
  // The menu (and an unanswered confirm) belongs to someone still here.
  const menuPersonLeft = menu !== null && !people.some((person) => person.id === menu.person.id);
  useEffect(() => {
    if (menuPersonLeft) setMenu(null);
  }, [menuPersonLeft]);

  return (
    <>
    <VoiceRoomCard
      name={room.name}
      people={shown}
      youId={user?.id ?? null}
      speaking={speaking}
      youAreHere={youAreHere}
      open={open}
      canJoin={can('connect')}
      joining={joining}
      onJoin={onJoin}
      onOpen={onOpen}
      onEdit={onEdit ? editRoom : undefined}
      onPersonActions={onPersonActions}
    />
    {menu !== null && !menuPersonLeft && (
      <Suspense fallback={null}>
        <RoomUserMenu
          key={menu.asked}
          open={menu.open}
          identity={menu.person.id}
          name={menu.person.name}
          avatarFileId={menu.person.avatarFileId ?? null}
          communityId={menu.communityId}
          inYourCall={youAreHere}
          deafened={menu.person.deafened}
          anchor={menu.request.anchor}
          point={menu.request.via === 'keyboard' ? undefined : { x: menu.request.x, y: menu.request.y }}
          onClose={closeMenu}
        />
        {menu.open && <CloseOnRouteChange onChange={closeMenu} />}
      </Suspense>
    )}
    </>
  );
}
