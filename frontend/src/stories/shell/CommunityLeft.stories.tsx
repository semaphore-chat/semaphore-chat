/**
 * The community left island (shell/lounge/pieces/community, design §3.3) in the real ThreeIslands
 * template: the header and its menu, the channels, the voice rooms and the user's card. Views with the
 * mock-ups' sample data; the connected island is in the `lounge-frame--three-islands-*` stories.
 * A phone shows the left pane (a community home) and no user card.
 */
import { useEffect, useState, type JSX } from 'react';
import { ConfirmDialog, useToasts, useWidthRange, type ConfirmDialogProps, type RowActionsRequest } from '../../kit';
import type { ChannelLevelChoice } from '../../data/channelNotifications';
import { useTouchFirst } from '../../data/touchFirst';
import { MARK_ALL_READ_FAILED } from '../../hooks/useMarkCommunityRead';
import { ChannelActionsView, type ChannelActionsViewProps } from '../../shell/lounge/pieces/community/ChannelActions';
import type { ChannelItem } from '../../shell/lounge/pieces/community/ChannelSection';
import { LEAVE_LABEL, leaveDescription, leaveTitle } from '../../shell/lounge/pieces/community/leaveCommunity';
import { SignOutQuestionHost } from '../../shell/lounge/pieces/signOutConfirm';
import { useSignOutRequest } from '../../shell/lounge/pieces/signOutRequest';
import { ClickOnMount } from '../fixtures/interactions';
import { CommunityLeftView, type CommunityLeftViewProps } from '../../shell/lounge/pieces/community/CommunityLeft';
import { VoiceRoomCard, type VoiceRoomCardProps } from '../../shell/lounge/pieces/community/VoiceRoomCard';
import { UserCard } from '../../shell/lounge/pieces/community/UserCard';
import { MembersIsland } from '../../shell/lounge/pieces/MembersIsland';
import type { ModeName } from '../../theme/derive/derivePalette';
import {
  AFK,
  CHANNELS,
  failed,
  FIVE_CHANNELS,
  HEADER,
  MEMBER_GROUPS,
  loading,
  LONG,
  MARKED,
  manyChannels,
  noop,
  NOW,
  ready,
  room,
  SQUAD,
  SQUAD_HERE,
  TWELVE,
  USER_AWAY,
  USER_IDLE,
  USER_DEAFENED,
  USER_IN_CALL,
  USER_MUTED,
  USER_SERVER_MUTED,
  useUserCardShown,
} from '../fixtures/loungeCommunity';
import { CommunityPage } from '../fixtures/LoungeCommunityPage';

interface LeftOptions {
  mode?: ModeName;
  view?: Partial<Omit<CommunityLeftViewProps, 'rooms'>>;
  channels?: Partial<CommunityLeftViewProps['channels']>;
  rooms?: VoiceRoomCardProps[];
  user?: typeof USER_IN_CALL | null;
  members?: boolean;
  /** Open the user card's account menu; `signOut` goes on to its Sign out… (the question). */
  account?: 'menu' | 'signOut';
  /** The members: left out, the template's default (shown at wide, closed below). */
  rightOpen?: boolean;
}

/** The sign-out question as the connected card asks it; nothing is signed out in a story. */
const NEVER = () => new Promise<void>(() => undefined);

/**
 * What the account stories press. Module-level so their identity never changes: ClickOnMount runs again
 * when `find` changes, and a new function each render would press again on every render (a loop).
 */
const findAccountMenu = (): HTMLElement | null => document.querySelector<HTMLElement>('button[aria-label="Account menu"]');
const findSignOutItem = (): HTMLElement | null =>
  [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((item) => item.textContent?.trim() === 'Sign out…') ?? null;

interface StoryUserCardProps {
  user: typeof USER_IN_CALL;
  account?: LeftOptions['account'];
}

/** The user card under the frame's sign-out question (the shared host, inside the page's KitProvider). */
function StoryUserCard(props: StoryUserCardProps): JSX.Element {
  return (
    <SignOutQuestionHost run={NEVER}>
      <StoryUserCardBody {...props} />
    </SignOutQuestionHost>
  );
}

function StoryUserCardBody({ user, account }: StoryUserCardProps): JSX.Element {
  const requestSignOut = useSignOutRequest();
  return (
    <>
      <UserCard {...user} onSignOut={requestSignOut} onShortcuts={() => undefined} />
      {account && <ClickOnMount find={findAccountMenu} />}
      {account === 'signOut' && <ClickOnMount find={findSignOutItem} />}
    </>
  );
}

function Left({ mode, view, channels, rooms = [SQUAD_HERE, AFK], user = USER_IN_CALL, members = false, account, rightOpen }: LeftOptions): JSX.Element {
  const userShown = useUserCardShown();
  return (
    <CommunityPage
      mode={mode}
      rightOpen={rightOpen}
      left={
        <CommunityLeftView
          access="ok"
          header={HEADER}
          onLeave={noop}
          {...view}
          channels={{
            channels: CHANNELS,
            selectedId: 'ch-general',
            hrefFor: (id) => `#${id}`,
            state: ready(),
            ...channels,
          }}
          rooms={rooms.map((r) => (
            <VoiceRoomCard key={r.name} {...r} />
          ))}
        />
      }
      leftFooter={userShown && user ? <StoryUserCard user={user} account={account} /> : undefined}
      right={
        members ? (
          <MembersIsland
            groups={MEMBER_GROUPS}
            aroundCount={9}
            allLoaded
            onLoadMore={noop}
            loadingMore={false}
            state={ready()}
            onOpenProfile={noop}
            now={NOW}
          />
        ) : undefined
      }
    />
  );
}

/** The mock-up (Chat): in Squad Up with dropbear talking, general selected, clips with 2 mentions; the members beside. */
export const Default = () => <Left members />;

/** The same, light. */
export const Light = () => <Left mode="light" members />;

/** Not in a call: every room offers Join, the user card has no mute or deafen. */
export const NotInCall = () => (
  <Left rooms={[room({ name: 'Squad Up', people: SQUAD.slice(0, 2) }), AFK]} user={USER_IDLE} />
);

/** Rooms (native's rows): three people, twelve people, empty, one joining (a spinner on its row). Each row joins and opens the room. */
export const VoiceRooms = () => (
  <Left
    user={USER_IDLE}
    rooms={[
      room({ name: 'Squad Up', people: SQUAD.slice(0, 2).concat({ id: 'u-aiko', name: 'aiko' }) }),
      room({ name: 'Raid night', people: TWELVE.filter((p) => p.id !== 'u-alexk').concat({ id: 'u-x', name: 'xan' }) }),
      room({ name: 'AFK', people: [] }),
      room({ name: 'Movie night', people: [], joining: true }),
    ]}
  />
);

/** You are here (connected while another channel is on screen: the strong row, a green speaker) with twelve, two talking. */
export const HereWithTwelve = () => (
  <Left rooms={[room({ name: 'Squad Up', people: TWELVE, youAreHere: true, speaking: new Set(['u-dropbear', 'u-pri']) }), AFK]} />
);

/** Joining is not allowed in one room (no permission): a lock for the speaker; the row only opens the room. */
export const CannotJoin = () => (
  <Left user={USER_IDLE} rooms={[room({ name: 'Staff call', people: SQUAD.slice(0, 2), canJoin: false }), AFK]} />
);

/**
 * The marks in your own room, native's order: Live (screen share), muted, muted by a moderator (the same mic off),
 * deafened, all three at once. dropbear, pri and you are in the speaking set: pri is muted, so only dropbear and you
 * wear the ring (inside the avatar).
 */
export const PeopleMarks = () => (
  <Left rooms={[room({ name: 'Squad Up', people: MARKED, youAreHere: true, speaking: new Set(['u-dropbear', 'u-alexk', 'u-pri']) }), AFK]} />
);

/** The room you are in is the screen on show: its row is the selected pill (no channel is selected then). */
export const RoomOnScreen = () => (
  <Left channels={{ selectedId: null }} rooms={[{ ...SQUAD_HERE, open: true }, AFK]} />
);

/** Another room's pre-join is on screen (you are not in it): that row is selected and still says Join. */
export const PreJoinOnScreen = () => (
  <Left user={USER_IDLE} channels={{ selectedId: null }} rooms={[room({ name: 'Squad Up', people: SQUAD.slice(0, 2), open: true }), AFK]} />
);

/** A plain member: no community menu, the header is not a button. */
export const NoPermission = () => <Left view={{ header: { ...HEADER, actions: [] } }} />;

/** No "N online": the whole community's online count is not known. */
export const NoAroundCount = () => <Left view={{ header: { ...HEADER, aroundCount: null } }} />;

/** Six channels: an announcement channel (megaphone), two private, unread without a mention (bold) beside mentions, lfg selected. */
export const FiveChannels = () => <Left channels={{ channels: FIVE_CHANNELS, selectedId: 'ch-lfg' }} />;

/** The server lists you in Squad Up but this device is not connected (you are in it on another device): you are "(you)", the row still joins. */
export const HereOnAnotherDevice = () => (
  <Left user={USER_IDLE} rooms={[room({ name: 'Squad Up', people: SQUAD }), AFK]} />
);

/** No channels yet (and no voice rooms). */
export const ZeroChannels = () => <Left channels={{ channels: [], state: ready(true) }} rooms={[]} />;

/** Voice rooms but no text channel: "No text channels yet". */
export const NoTextChannels = () => <Left channels={{ channels: [], state: ready(true), hasRooms: true }} />;

/** 200 channels: the island scrolls, the user card stays at its foot. */
export const TwoHundredChannels = () => <Left channels={{ channels: manyChannels(200), selectedId: 'ch-3' }} />;

/** Long names everywhere: they cut with an ellipsis, nothing scrolls sideways. */
export const LongNames = () => (
  <Left
    view={{ header: { ...HEADER, name: 'The Couch Co-op and Friends of the Couch International Society' } }}
    channels={{
      channels: [
        { id: 'ch-long', name: LONG, unread: true, mentions: 120, isPrivate: true, announcement: false },
        ...CHANNELS,
      ],
    }}
    rooms={[
      room({
        name: 'The room with a name far too long for the column it lives in',
        people: [{ id: 'u-long', name: 'somebody-with-a-very-long-username-indeed' }, ...SQUAD.slice(0, 1)],
      }),
    ]}
    user={{ ...USER_IN_CALL, name: 'alexk-with-a-very-long-display-name', line: 'In The room with a name far too long' }}
  />
);

/** Loading: the header and six row skeletons. */
export const Loading = () => <Left view={{ header: { ...HEADER, name: null } }} channels={{ state: loading() }} rooms={[]} />;

/** The channels failed to load: Try again in the island. */
export const LoadError = () => <Left channels={{ state: failed() }} rooms={[]} />;

/** Not a member (403/404). */
export const NotMember = () => <Left view={{ access: 'notMember' }} rooms={[]} user={null} />;

/** In a call, muted: the user card says so (status only; the controls are on the call bar). */
/** You are idle: the card's avatar shows the away dot and the line says Idle. */
export const UserAway = () => <Left user={USER_AWAY} />;

export const UserMuted = () => <Left user={USER_MUTED} />;

/** In a call, deafened. */
export const UserDeafened = () => <Left user={USER_DEAFENED} />;

/** In a call, muted by a moderator. */
export const UserServerMuted = () => <Left user={USER_SERVER_MUTED} />;

/** In a call with push-to-talk on V. */
export const UserPushToTalk = () => <Left user={{ ...USER_IN_CALL, call: { mic: 'pushToTalk', deafened: false, keyLabel: 'V' } }} />;

/** The user card's account menu open: Settings, Keyboard shortcuts, Your profile, Sign out…. A phone has no user card (the All sheet has these). */
export const AccountMenu = () => <Left user={USER_IDLE} account="menu" />;

/** Sign out… asks first: the question over the screen. Cancel returns to the account menu's button. */
export const SignOutQuestion = () => <Left user={USER_IDLE} account="signOut" />;

/** The community menu's button: the menu stories press it once. */
const findCommunityMenu = (): HTMLElement | null =>
  document.querySelector<HTMLElement>('button[aria-label$=", community menu"]');

/** The community menu open: Mark all as read, Entrance sound, Community settings, then (after a divider) Leave community in the danger colour. */
export const CommunityMenu = () => (
  <>
    <Left />
    <ClickOnMount find={findCommunityMenu} />
  </>
);

/** Nothing unread in the community: Mark all as read is off. */
export const CommunityMenuNothingUnread = () => (
  <>
    <Left view={{ header: { ...HEADER, unread: false } }} />
    <ClickOnMount find={findCommunityMenu} />
  </>
);

/** A plain member's menu: no settings to manage. */
export const CommunityMenuLeaveOnly = () => (
  <>
    <Left view={{ header: { ...HEADER, actions: ['markRead', 'entrance', 'leave'] } }} />
    <ClickOnMount find={findCommunityMenu} />
  </>
);

/** The Leave question over the island, drawn in one phase without running anything. */
function LeaveQuestion({
  name = 'Couch Co-op',
  inCall = false,
  ...props
}: Partial<ConfirmDialogProps> & { name?: string; inCall?: boolean }): JSX.Element {
  // Inside the page (the island's dialog slot), so it has the page's kit theme and overlay host.
  return (
    <Left
      view={{
        header: { ...HEADER, name },
        dialogs: (
          <ConfirmDialog
            phase="confirming"
            error={null}
            title={leaveTitle(name)}
            description={leaveDescription(inCall)}
            confirmLabel={LEAVE_LABEL}
            onConfirm={noop}
            onCancel={noop}
            onPresence={noop}
            {...props}
          />
        ),
      }}
    />
  );
}

/** "Leave Couch Co-op?": what is lost, and how to come back. */
export const LeaveCommunity = () => <LeaveQuestion />;

/** In a call in this community: the call ends too, and the question says so. */
export const LeaveCommunityInCall = () => <LeaveQuestion inCall />;

/** Asked the server: the button is busy, nothing goes until it agrees. */
export const LeaveCommunityWorking = () => <LeaveQuestion phase="working" />;

/** The owner is refused: the server's words in the dialog, the community stays. */
export const LeaveCommunityOwnerRefused = () => (
  <LeaveQuestion
    phase="failed"
    error="The owner can't leave the community. Transfer ownership first, or delete the community."
  />
);

/** A long community name in the title. */
export const LeaveCommunityLongName = () => <LeaveQuestion name={LONG} inCall />;

/**
 * The header as the community home gives it: "N online" opens the members where they are not beside the list
 * (a Sheet on a phone and at compact), and at wide, with the members island shown, it is plain text again.
 */
function MembersHeader({
  name = 'Couch Co-op',
  aroundCount = 9,
  membersOpen,
  channels,
}: {
  name?: string;
  aroundCount?: number | null;
  /** The members island at wide: left out, shown. */
  membersOpen?: boolean;
  channels?: LeftOptions['channels'];
}): JSX.Element {
  const range = useWidthRange();
  const shown = range === 'wide' && membersOpen !== false;
  return (
    <Left
      members
      rightOpen={range === 'wide' ? membersOpen : undefined}
      view={{ header: { ...HEADER, name, aroundCount, onShowMembers: noop, membersShown: shown } }}
      channels={channels}
    />
  );
}

/** "9 online" is a button on a phone and at compact ("9 online, show members"); plain text beside the island at wide. */
export const MembersButton = () => <MembersHeader />;

/** No count known: the button says "Members". */
export const MembersButtonNoCount = () => <MembersHeader aroundCount={null} />;

/** A long community name and a large count: the name cuts, the button keeps its words. */
export const MembersButtonLongName = () => (
  <MembersHeader name="The Couch Co-op and Friends of the Couch International Society" aroundCount={12345} />
);

/** At wide with the members island closed: the button is back, to open it again. */
export const MembersButtonIslandClosed = () => <MembersHeader membersOpen={false} />;

/** A tapped channel row while the chat loads: lfg is busy (a spinner at its end, `aria-busy`). */
export const BusyChannelRow = () => <MembersHeader channels={{ busyId: 'ch-lfg' }} />;

/** Focuses an element once it shows (polls briefly): a hover-or-focus control made visible for the screenshot. */
function FocusOnMount({ selector }: { selector: string }): null {
  useEffect(() => {
    let tries = 0;
    const timer = window.setInterval(() => {
      const element = document.querySelector<HTMLElement>(selector);
      tries += 1;
      if (element) element.focus();
      if (element || tries > 30) window.clearInterval(timer);
    }, 100);
    return () => window.clearInterval(timer);
  }, [selector]);
  return null;
}

const MANAGER_ROOMS = [
  { ...SQUAD_HERE, onEdit: noop },
  { ...AFK, onEdit: noop },
];

/** Someone who may manage channels: "+" on the Channels and Voice rooms headings; a gear on a row on hover or focus. */
export const Manager = () => <Left channels={{ onCreate: noop, onEdit: noop }} view={{ onCreateRoom: noop }} rooms={MANAGER_ROOMS} />;

/** A manager, light. */
export const ManagerLight = () => <Left mode="light" channels={{ onCreate: noop, onEdit: noop }} view={{ onCreateRoom: noop }} rooms={MANAGER_ROOMS} />;

/** A manager's gear on the focused clips row (the keyboard reaches it with Right from the row). */
export const ManagerGearFocused = () => (
  <>
    <Left channels={{ onCreate: noop, onEdit: noop }} view={{ onCreateRoom: noop }} rooms={MANAGER_ROOMS} />
    <FocusOnMount selector='button[aria-label="Edit #clips"]' />
  </>
);

/** A manager's gear on the selected row and on a long name: the name cuts before it. */
export const ManagerGearLongName = () => (
  <>
    <Left
      channels={{
        channels: [{ id: 'ch-long', name: LONG, unread: false, mentions: 0, isPrivate: true, announcement: false }, ...CHANNELS],
        selectedId: 'ch-long',
        onCreate: noop,
        onEdit: noop,
      }}
      view={{ onCreateRoom: noop }}
      rooms={MANAGER_ROOMS}
    />
    <FocusOnMount selector='button[aria-label^="Edit #the"], button[aria-label^="Edit #"]' />
  </>
);

/** clips is muted with mentions (dimmed, the badge stays), lfg is muted with new messages (dimmed, no bold), memes is not. */
const MUTED_CHANNELS: ChannelItem[] = CHANNELS.map((channel) => {
  if (channel.id === 'ch-clips') return { ...channel, muted: true };
  if (channel.id === 'ch-lfg') return { ...channel, unread: true, muted: true };
  if (channel.id === 'ch-memes') return { ...channel, unread: true };
  return channel;
});

/** Muted channels in the list. */
export const ChannelsMuted = () => <Left channels={{ channels: MUTED_CHANNELS }} />;

/** The same, light. */
export const ChannelsMutedLight = () => <Left mode="light" channels={{ channels: MUTED_CHANNELS }} />;

/** You are in the muted channel: the selected pill looks as any other. */
export const ChannelMutedSelected = () => <Left channels={{ channels: MUTED_CHANNELS, selectedId: 'ch-clips' }} />;

interface ActionsStoryProps {
  /** The row whose actions are asked for on mount, by a right-click. */
  openOn: string;
  level?: ChannelLevelChoice;
  /** The channel's level is not read yet. */
  loading?: boolean;
}

/** The list with its rows' actions, as the connected island wires them (nothing is saved: the choice is local). */
function LeftWithActions({ openOn, level = 'default', loading: unknown = false }: ActionsStoryProps): JSX.Element {
  const touch = useTouchFirst(useWidthRange());
  const [target, setTarget] = useState<{ id: string; request: RowActionsRequest; open: boolean } | null>(null);
  const [choice, setChoice] = useState<ChannelLevelChoice>(level);
  const channels = MUTED_CHANNELS.map((channel) => (channel.id === openOn ? { ...channel, muted: choice === 'none' } : channel));
  useEffect(() => {
    let tries = 0;
    const timer = setInterval(() => {
      const row = document.querySelector<HTMLElement>(`[data-lounge-row="${openOn}"]`);
      tries += 1;
      if (row === null && tries < 40) return;
      clearInterval(timer);
      if (row === null) return;
      const box = row.getBoundingClientRect();
      setTarget({ id: openOn, open: true, request: { via: 'pointer', x: box.left + box.width / 3, y: box.bottom, anchor: row } });
    }, 100);
    return () => clearInterval(timer);
  }, [openOn]);
  const channel = channels.find((entry) => entry.id === target?.id);
  let dialogs: ChannelActionsViewProps | null = null;
  if (target !== null && channel !== undefined) {
    dialogs = {
      open: target.open,
      name: channel.name,
      request: target.request,
      touch,
      unread: channel.unread || channel.mentions > 0,
      notifications: { choice, defaultLevel: 'mentions', known: !unknown, busy: false },
      onMarkRead: noop,
      onChoose: setChoice,
      onClose: () => setTarget((current) => current && { ...current, open: false }),
    };
  }
  return (
    <Left
      channels={{
        channels,
        onOpenActions: (id, request) => setTarget({ id, request, open: true }),
      }}
      view={{ dialogs: dialogs && <ChannelActionsView {...dialogs} /> }}
    />
  );
}

/** A channel with mentions, on its default level: Mark as read, the levels, "Use default (Only @mentions)" checked. */
export const ChannelMenu = () => <LeftWithActions openOn="ch-clips" />;

/** A muted channel: "Nothing" is checked, and the default is not named. */
export const ChannelMenuMuted = () => <LeftWithActions openOn="ch-lfg" level="none" />;

/** A channel with nothing new: Mark as read is off. */
export const ChannelMenuRead = () => <LeftWithActions openOn="ch-general" />;

/** The channel's level is still being read: the levels are off. */
export const ChannelMenuLoading = () => <LeftWithActions openOn="ch-clips" loading />;

function ActionFailure({ message }: { message: string }): null {
  const toasts = useToasts();
  useEffect(() => {
    toasts.show({ tone: 'danger', message });
  }, [toasts, message]);
  return null;
}

/** The server refused a level change. */
export const ChannelLevelFailed = () => <Left view={{ dialogs: <ActionFailure message="Couldn't change the notification level" /> }} />;

/** "Mark all as read" failed. */
export const CommunityMarkReadFailed = () => <Left view={{ dialogs: <ActionFailure message={MARK_ALL_READ_FAILED} /> }} />;

/** Mark as read could not be sent. */
export const ChannelMarkReadFailed = () => <Left view={{ dialogs: <ActionFailure message="Couldn't mark the channel as read" /> }} />;
