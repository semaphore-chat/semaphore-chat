/**
 * The Friends page (`/friends`, #848 C4 I3; the Friends mock-up, lounge-canvas `Friends*.dc.html`): the inbox in the
 * left island with its Friends entry current, and in the centre the tabs Online / All / Pending / Blocked and Add
 * friend. The tab is in the URL (`?tab=`, replaced, as the inbox's tabs); Add friend is pushed (`?add=1`), so on a
 * phone, where it is its own screen, Back returns to the list.
 *
 * - Online and All: your friends under their instance's header (a web client is on one instance, so one header),
 *   online first. Idle counts as online, shown away. A row opens the conversation; More
 *   has View profile, Remove friend and Block (blocking also ends the friendship, on the server).
 * - Pending: Incoming (Accept, Decline) and Sent (Cancel) in one list. Its badge counts incoming only, as Discord's.
 * - Blocked: Unblock.
 * - Add friend: a people search, each match with where you stand with them, then the requests still waiting.
 *
 * No right island: nothing says where each friend is across communities (Discord's Active now), so it is left out.
 */
import { useCallback, useContext, useEffect, useId, useMemo, useRef, useState, type JSX, type ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import {
  Alert,
  Button,
  Icon,
  IconButton,
  LoadState,
  Pill,
  PanelPane,
  Skeleton,
  Stack,
  Tabs,
  Text,
  TextField,
  personColour,
  tabElementId,
  useConfirmDestructive,
  useKitPalette,
  useListFocus,
  useQueryLoadState,
  useToasts,
  useWidthRange,
  type LoadController,
  type IconName,
  type TabItem,
} from '../../../kit';
import {
  FRIENDS_ADD_PATH,
  FRIENDS_PATH,
  FRIENDS_TABS,
  friendsTabPath,
  friendsViewFromSearch,
  matchesFilter,
  relationships,
  useBlockedUsers,
  useFriendActions,
  useFriends,
  useFriendSearch,
  usePendingRequests,
  type Friend,
  type FriendMatch,
  type FriendPerson,
  type FriendRequest,
  type FriendsTab,
} from '../../../data/friends';
import { dmConversationPath, INBOX_PATH } from '../../../data/inbox';
import { useInstanceIdentity } from '../../../data/myCommunities';
import { useStartConversation } from '../../../data/profile';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { previousPathname } from '../../routeMemory';
import { BlockedRow, FriendRow, MatchRow, RequestRow } from '../pieces/friends/FriendRows';
import {
  ADD_FRIEND_LEAD,
  EMPTY,
  FILTER_PLACEHOLDER,
  TAB_LABEL,
  friendsSummary,
  peopleOn,
} from '../pieces/friends/friendsModel';
import type { ThreeIslandsScreen } from '../screen';

const TITLE = 'Friends';

/** The clock for "seen 2h ago" and "3 days ago": once a minute. */
function useMinuteClock(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, []);
  return now;
}

// ── Small parts ─────────────────────────────────────────────────────────────

/** A list's section header: "● moss.social 6", "Incoming 2". */
function Section({ title, count, dot, children }: { title: string; count: number; dot?: string; children: ReactNode }): JSX.Element {
  const id = useId();
  return (
    <section aria-labelledby={id}>
      <div style={{ padding: '12px 12px 4px' }}>
        <Stack direction="row" gap="sm">
          {dot !== undefined && (
            <span aria-hidden="true" style={{ width: 8, height: 8, borderRadius: '50%', background: dot, flexShrink: 0 }} />
          )}
          <Text variant="meta" as="h3">
            <span id={id}>{title}</span>
          </Text>
          <Text variant="meta" tone="secondary">
            {count}
          </Text>
        </Stack>
      </div>
      {children}
    </section>
  );
}

/** A round plate behind an icon: the header's and the empty states'. */
function IconPlate({ icon, size }: { icon: IconName; size: number }): JSX.Element {
  const palette = useKitPalette();
  return (
    <span
      aria-hidden="true"
      style={{
        display: 'inline-flex',
        alignItems: 'center',
        justifyContent: 'center',
        flexShrink: 0,
        width: size,
        height: size,
        borderRadius: '50%',
        background: palette.fill,
        color: palette.accentText,
      }}
    >
      <Icon name={icon} size={size > 40 ? 'lg' : 'sm'} tone="inherit" />
    </span>
  );
}

function EmptyTab({ tab, onAdd }: { tab: FriendsTab; onAdd(): void }): JSX.Element {
  const empty = EMPTY[tab];
  return (
    <div
      style={{
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'center',
        textAlign: 'center',
        gap: 8,
        maxWidth: 360,
        margin: '0 auto',
        padding: '48px 16px',
      }}
    >
      <IconPlate icon={empty.icon} size={56} />
      <Text variant="section" as="h2">
        {empty.title}
      </Text>
      <Text tone="secondary" as="p">
        {empty.body}
      </Text>
      {empty.addFriend && (
        <Button variant="primary" startIcon={<Icon name="UserPlus" size="sm" />} onClick={onAdd}>
          Add friend
        </Button>
      )}
    </div>
  );
}

/** A line of words in a list's place, inset as the rows' text is. */
function ListNote({ children }: { children: string }): JSX.Element {
  return (
    <div style={{ padding: '12px 12px 4px' }}>
      <Text tone="secondary" as="p">
        {children}
      </Text>
    </div>
  );
}

function NoMatch({ filter }: { filter: string }): JSX.Element {
  return <ListNote>{`No one matches “${filter.trim()}”`}</ListNote>;
}

function RowSkeletons({ count = 6 }: { count?: number }): JSX.Element {
  return (
    <Stack gap="sm">
      {Array.from({ length: count }, (_, index) => (
        <Stack key={index} direction="row" gap="sm">
          <Skeleton shape="circle" size="md" />
          <Stack gap="xs" fill>
            <Skeleton shape="text" lines={2} />
          </Stack>
        </Stack>
      ))}
    </Stack>
  );
}

const noRows = () => false;

// ── Rows with their actions ─────────────────────────────────────────────────

/** Runs a row's action: the row is busy until it settles, and a failure says so in a toast. */
function useRowAction() {
  const toasts = useToasts();
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const run = useCallback(
    async (key: string, action: () => Promise<unknown>, failed: string) => {
      setBusy((previous) => new Set(previous).add(key));
      try {
        await action();
      } catch {
        toasts.show({ id: `friends-${key}`, tone: 'danger', message: failed });
      } finally {
        setBusy((previous) => {
          const next = new Set(previous);
          next.delete(key);
          return next;
        });
      }
    },
    [toasts],
  );
  return { busy, run };
}

interface FriendListProps {
  tab: 'online' | 'all';
  friends: readonly Friend[];
  filter: string;
  instance: string;
  now: number;
  busy: ReadonlySet<string>;
  onAdd(): void;
  onMessage(friend: Friend): void;
  onProfile(friend: Friend): void;
  onRemove(friend: Friend): void;
  onBlock(friend: Friend): void;
}

function FriendList({ tab, friends, filter, instance, now, busy, onAdd, ...actions }: FriendListProps): JSX.Element {
  const inTab = useMemo(() => (tab === 'online' ? friends.filter((friend) => friend.online) : friends), [tab, friends]);
  const shown = useMemo(() => inTab.filter((friend) => matchesFilter(friend, filter)), [inTab, filter]);
  const rows = useMemo(() => shown.map((friend) => ({ id: friend.id, label: friend.name, disabled: false })), [shown]);
  const list = useListFocus({ rows, selected: null });
  if (inTab.length === 0) return <EmptyTab tab={friends.length === 0 ? 'all' : tab} onAdd={onAdd} />;
  if (shown.length === 0) return <NoMatch filter={filter} />;
  return (
    <Section title={instance} count={shown.length} dot={personColour(instance)}>
      <div {...list.listProps}>
        {shown.map((friend) => (
          <FriendRow key={friend.id} friend={friend} now={now} focus={list.rowFocus(friend.id)} busy={busy.has(friend.id)} {...actions} />
        ))}
      </div>
    </Section>
  );
}

interface PendingListProps {
  incoming: readonly FriendRequest[];
  sent: readonly FriendRequest[];
  filter: string;
  instance: string;
  now: number;
  busy: ReadonlySet<string>;
  onAdd(): void;
  onAccept(request: FriendRequest): void;
  onDecline(request: FriendRequest): void;
  onCancel(request: FriendRequest): void;
}

function PendingList({ incoming, sent, filter, instance, now, busy, onAdd, onAccept, onDecline, onCancel }: PendingListProps): JSX.Element {
  if (incoming.length === 0 && sent.length === 0) return <EmptyTab tab="pending" onAdd={onAdd} />;
  const keep = (request: FriendRequest) => matchesFilter(request.person, filter);
  const shownIn = incoming.filter(keep);
  const shownSent = sent.filter(keep);
  if (shownIn.length === 0 && shownSent.length === 0) return <NoMatch filter={filter} />;
  return (
    <>
      {shownIn.length > 0 && (
        <Section title="Incoming" count={shownIn.length}>
          {shownIn.map((request) => (
            <RequestRow
              key={request.friendshipId}
              request={request}
              direction="incoming"
              instance={instance}
              now={now}
              busy={busy.has(request.friendshipId)}
              onAccept={onAccept}
              onDecline={onDecline}
            />
          ))}
        </Section>
      )}
      {shownSent.length > 0 && (
        <Section title="Sent" count={shownSent.length}>
          {shownSent.map((request) => (
            <RequestRow
              key={request.friendshipId}
              request={request}
              direction="sent"
              instance={instance}
              now={now}
              busy={busy.has(request.friendshipId)}
              onCancel={onCancel}
            />
          ))}
        </Section>
      )}
    </>
  );
}

function BlockedList({ blocked, filter, busy, onUnblock, onAdd }: {
  blocked: readonly FriendPerson[];
  filter: string;
  busy: ReadonlySet<string>;
  onUnblock(person: FriendPerson): void;
  onAdd(): void;
}): JSX.Element {
  if (blocked.length === 0) return <EmptyTab tab="blocked" onAdd={onAdd} />;
  const shown = blocked.filter((person) => matchesFilter(person, filter));
  if (shown.length === 0) return <NoMatch filter={filter} />;
  return (
    <Section title="Blocked" count={shown.length}>
      {shown.map((person) => (
        <BlockedRow key={person.id} person={person} busy={busy.has(person.id)} onUnblock={onUnblock} />
      ))}
    </Section>
  );
}

// ── Add friend ──────────────────────────────────────────────────────────────

interface AddFriendPanelProps {
  phone: boolean;
  instance: string;
  known: ReturnType<typeof relationships>;
  sent: readonly FriendRequest[];
  now: number;
  busy: ReadonlySet<string>;
  onSend(match: FriendMatch): void;
  onAccept(match: FriendMatch): void;
  onCancel(request: FriendRequest): void;
}

function AddFriendPanel({ phone, instance, known, sent, now, busy, onSend, onAccept, onCancel }: AddFriendPanelProps): JSX.Element {
  const search = useFriendSearch(known);
  const field = useRef<HTMLInputElement | HTMLTextAreaElement>(null);
  // Opening Add friend is asking to type: the field takes focus.
  useEffect(() => {
    field.current?.focus();
  }, []);

  let results: ReactNode = null;
  if (search.status === 'loading') {
    results = (
      <div role="status" aria-label="Searching">
        <RowSkeletons count={3} />
      </div>
    );
  } else if (search.status === 'error') {
    results = (
      <Alert severity="danger" title="Couldn't search for people" action={{ label: 'Try again', onClick: search.retry }}>
        Check your connection and try again.
      </Alert>
    );
  } else if (search.status === 'ready') {
    results =
      search.matches.length === 0 ? (
        <ListNote>{`No one called “${search.text.trim()}” on ${instance}`}</ListNote>
      ) : (
        <Section title={peopleOn(search.matches.length, instance)} count={search.matches.length}>
          {search.matches.map((match) => (
            <MatchRow key={match.person.id} match={match} busy={busy.has(match.person.id)} onSend={onSend} onAccept={onAccept} />
          ))}
        </Section>
      );
  }

  return (
    <Stack gap="md">
      {!phone && (
        <Stack gap="xs">
          <Text variant="title" as="h2">
            Add friend
          </Text>
          <Text tone="secondary" as="p">
            {ADD_FRIEND_LEAD}
          </Text>
        </Stack>
      )}
      {phone && (
        <Text tone="secondary" as="p">
          {ADD_FRIEND_LEAD}
        </Text>
      )}
      <Stack direction="row" gap="sm">
        <InstanceChip name={instance} />
        <Stack fill gap="xs">
          <TextField
            ref={field}
            label="Search by username"
            labelHidden
            type="search"
            shape="round"
            startIcon="Search"
            placeholder="Search by username"
            value={search.text}
            onChange={search.setText}
            autoComplete="off"
            spellCheck={false}
          />
        </Stack>
      </Stack>
      {results}
      {sent.length > 0 && (
        <Section title="Waiting for an answer" count={sent.length}>
          {sent.map((request) => (
            <RequestRow
              key={request.friendshipId}
              request={request}
              direction="sent"
              instance={instance}
              now={now}
              busy={busy.has(request.friendshipId)}
              onCancel={onCancel}
            />
          ))}
        </Section>
      )}
    </Stack>
  );
}

/** The instance people are searched on. A web client is signed in to one, so it is a label, not a menu. */
function InstanceChip({ name }: { name: string }): JSX.Element {
  return <Pill tone="neutral" size="md">{name}</Pill>;
}

// ── The page ────────────────────────────────────────────────────────────────

type Pending = { kind: 'remove' | 'block'; friend: Friend } | null;

export function FriendsBody(): JSX.Element {
  const navigate = useNavigate();
  const location = useLocation();
  const { tab, adding } = friendsViewFromSearch(location.search);
  const range = useWidthRange();
  const phone = range === 'phone';
  const now = useMinuteClock();
  const tabsId = useId();
  const panelId = `${tabsId}-panel`;

  const { instanceName } = useInstanceIdentity();
  const friendsData = useFriends();
  const pending = usePendingRequests();
  const blockedData = useBlockedUsers();
  const actions = useFriendActions();
  const { start } = useStartConversation();
  const profile = useContext(UserProfileContext);
  const { busy, run } = useRowAction();
  const toasts = useToasts();

  const known = useMemo(
    () => relationships(friendsData.friends, { incoming: pending.incoming, sent: pending.sent }, blockedData.blocked),
    [friendsData.friends, pending.incoming, pending.sent, blockedData.blocked],
  );

  // The filter belongs to the tab it was typed on.
  const [filter, setFilter] = useState({ tab, text: '' });
  const filterText = filter.tab === tab ? filter.text : '';

  const friendsLoad = useQueryLoadState(friendsData.query, { notifyId: 'lounge-friends-list', resetKey: 'friends', isEmpty: noRows });
  const pendingLoad = useQueryLoadState(pending.query, { notifyId: 'lounge-friends-pending', resetKey: 'pending', isEmpty: noRows });
  const blockedLoad = useQueryLoadState(blockedData.query, { notifyId: 'lounge-friends-blocked', resetKey: 'blocked', isEmpty: noRows });
  const load: Record<FriendsTab, LoadController> = { online: friendsLoad, all: friendsLoad, pending: pendingLoad, blocked: blockedLoad };

  const goTab = useCallback((next: FriendsTab) => navigate(friendsTabPath(next), { replace: true }), [navigate]);
  const openAdd = useCallback(() => navigate(FRIENDS_ADD_PATH, { state: { friendsAddFrom: FRIENDS_PATH } }), [navigate]);
  const back = useCallback(() => {
    if (adding) {
      if ((location.state as { friendsAddFrom?: string } | null)?.friendsAddFrom === FRIENDS_PATH) navigate(-1);
      else navigate(FRIENDS_PATH, { replace: true });
      return;
    }
    if (previousPathname() === INBOX_PATH) navigate(-1);
    else navigate(INBOX_PATH, { replace: true });
  }, [adding, location.state, navigate]);

  const [asked, setAsked] = useState<Pending>(null);
  const confirmRemove = useConfirmDestructive({
    title: asked ? `Remove ${asked.friend.name}?` : 'Remove this friend?',
    description: "They won't be told. You can send them a new request later.",
    confirmLabel: 'Remove friend',
    run: async () => {
      if (asked?.kind === 'remove') await actions.remove(asked.friend.friendshipId);
    },
    errorMessage: () => "Couldn't remove the friend. Try again.",
    onDone: () => setAsked(null),
  });
  const confirmBlock = useConfirmDestructive({
    title: asked ? `Block ${asked.friend.name}?` : 'Block this person?',
    description: "They'll be removed from your friends. They can't message you or send you requests until you unblock them.",
    confirmLabel: 'Block',
    run: async () => {
      if (asked?.kind === 'block') await actions.block(asked.friend.id);
    },
    errorMessage: () => "Couldn't block them. Try again.",
    onDone: () => setAsked(null),
  });

  const onMessage = useCallback(
    (friend: Friend) =>
      void run(
        friend.id,
        async () => {
          const id = await start(friend.id);
          navigate(dmConversationPath(id));
        },
        "Couldn't open the conversation. Try again.",
      ),
    [run, start, navigate],
  );
  const onProfile = useCallback((friend: Friend) => profile?.openProfile(friend.id), [profile]);
  const onRemove = (friend: Friend) => {
    setAsked({ kind: 'remove', friend });
    confirmRemove.request();
  };
  const onBlock = (friend: Friend) => {
    setAsked({ kind: 'block', friend });
    confirmBlock.request();
  };
  const onAccept = (request: FriendRequest) =>
    void run(request.friendshipId, () => actions.accept(request.friendshipId), "Couldn't accept the request. Try again.");
  const onDecline = (request: FriendRequest) =>
    void run(request.friendshipId, () => actions.decline(request.friendshipId), "Couldn't decline the request. Try again.");
  const onCancel = (request: FriendRequest) =>
    void run(request.friendshipId, () => actions.cancel(request.friendshipId), "Couldn't cancel the request. Try again.");
  const onUnblock = (person: FriendPerson) =>
    void run(
      person.id,
      async () => {
        await actions.unblock(person.id);
        toasts.show({ id: 'friends-unblocked', tone: 'positive', message: `Unblocked ${person.name}` });
      },
      "Couldn't unblock them. Try again.",
    );
  const onSend = (match: FriendMatch) =>
    void run(match.person.id, () => actions.send(match.person.id), "Couldn't send the request. Try again.");
  const onAcceptMatch = (match: FriendMatch) =>
    void run(
      match.person.id,
      async () => {
        if (match.friendshipId !== null) await actions.accept(match.friendshipId);
      },
      "Couldn't accept the request. Try again.",
    );

  const incoming = pending.incoming.length;
  const tabs = useMemo<TabItem[]>(
    () =>
      FRIENDS_TABS.map((id) => ({
        id,
        label: TAB_LABEL[id],
        count: id === 'pending' && incoming > 0 ? incoming : undefined,
        countTone: 'danger',
        panelId,
      })),
    [incoming, panelId],
  );
  const tabBar = (
    <Tabs
      id={tabsId}
      label="Friends"
      variant="segmented"
      fullWidth={phone}
      tabs={tabs}
      value={adding ? '' : tab}
      onChange={(id) => goTab(id as FriendsTab)}
    />
  );

  const addButton = phone ? (
    <IconButton icon="UserPlus" label="Add friend" variant="primary" size="lg" onClick={openAdd} />
  ) : (
    <Button variant={adding ? 'soft' : 'primary'} size="sm" startIcon={<Icon name="UserPlus" size="sm" />} onClick={adding ? undefined : openAdd}>
      Add friend
    </Button>
  );

  const header = phone ? (
    <Stack direction="row" gap="sm">
      <IconButton icon="ArrowLeft" label={adding ? 'Back to friends' : 'Back to the inbox'} variant="ghost" onClick={back} />
      <Stack gap="xs" fill>
        <Text variant="title" as="h1" truncate>
          {adding ? 'Add friend' : TITLE}
        </Text>
        {!adding && (
          <Text variant="small" tone="secondary" truncate>
            {friendsSummary(friendsData.online, incoming)}
          </Text>
        )}
      </Stack>
      {!adding && addButton}
    </Stack>
  ) : (
    <Stack direction="row" gap="md">
      <IconPlate icon="Users" size={32} />
      <Text variant="title" as="h1">
        {TITLE}
      </Text>
      {range === 'wide' && tabBar}
      <div style={{ flex: '1 1 auto' }} />
      {addButton}
    </Stack>
  );

  const filterField = (
    <TextField
      label={FILTER_PLACEHOLDER[tab]}
      labelHidden
      type="search"
      shape="round"
      startIcon="Search"
      placeholder={FILTER_PLACEHOLDER[tab]}
      value={filterText}
      onChange={(text) => setFilter({ tab, text })}
      autoComplete="off"
    />
  );

  let top: ReactNode;
  if (adding) top = phone ? undefined : range === 'wide' ? undefined : tabBar;
  else if (range === 'wide') top = filterField;
  else
    top = (
      <Stack gap="sm">
        {tabBar}
        {filterField}
      </Stack>
    );

  let body: ReactNode;
  if (adding) {
    body = (
      <AddFriendPanel
        phone={phone}
        instance={instanceName}
        known={known}
        sent={pending.sent}
        now={now}
        busy={busy}
        onSend={onSend}
        onAccept={onAcceptMatch}
        onCancel={onCancel}
      />
    );
  } else {
    let list: ReactNode;
    if (tab === 'online' || tab === 'all') {
      list = (
        <FriendList
          tab={tab}
          friends={friendsData.friends}
          filter={filterText}
          instance={instanceName}
          now={now}
          busy={busy}
          onAdd={openAdd}
          onMessage={onMessage}
          onProfile={onProfile}
          onRemove={onRemove}
          onBlock={onBlock}
        />
      );
    } else if (tab === 'pending') {
      list = (
        <PendingList
          incoming={pending.incoming}
          sent={pending.sent}
          filter={filterText}
          instance={instanceName}
          now={now}
          busy={busy}
          onAdd={openAdd}
          onAccept={onAccept}
          onDecline={onDecline}
          onCancel={onCancel}
        />
      );
    } else {
      list = <BlockedList blocked={blockedData.blocked} filter={filterText} busy={busy} onUnblock={onUnblock} onAdd={openAdd} />;
    }
    body = (
      <LoadState
        state={load[tab]}
        label={TAB_LABEL[tab]}
        skeleton={<RowSkeletons />}
        empty={null}
        errorTitle={tab === 'blocked' ? "Couldn't load the people you blocked" : tab === 'pending' ? "Couldn't load your requests" : "Couldn't load your friends"}
      >
        {list}
      </LoadState>
    );
  }

  return (
    <>
      <PanelPane header={header} top={top}>
        <div id={panelId} role="tabpanel" aria-labelledby={adding ? undefined : tabElementId(tabsId, tab)} aria-label={adding ? 'Add friend' : undefined}>
          {body}
        </div>
      </PanelPane>
      {confirmRemove.dialog}
      {confirmBlock.dialog}
    </>
  );
}

const friendsScreen: ThreeIslandsScreen = {
  template: 'threeIslands',
  place: 'inbox',
  phonePane: 'centre',
  Centre: FriendsBody,
  right: null,
  useTitle: () => TITLE,
};

export default friendsScreen;
