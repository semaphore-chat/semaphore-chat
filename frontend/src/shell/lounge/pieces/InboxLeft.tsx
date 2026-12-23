/**
 * The inbox's left island (design §1 "Left island, inbox"; the Inbox mock-up): the tabs All / Messages / Mentions
 * with their counts, and one keyboard list of conversations and mentions, newest first.
 *
 * The tab is in the URL (`data/inbox`): `/direct-messages` is All, `?tab=messages` Messages, and `/notifications`
 * Mentions (Discord's inbox has no notifications page: its Mentions tab is that page). A tab change replaces the
 * entry, so Back leaves the inbox instead of walking its tabs.
 *
 * Data: `useDmConversations` and `useInboxMentions` (the old shell's queries and keys), the counts from
 * `useUnreadSummary().inbox` (the one definition of the inbox count). A conversation opens its own route (I2b) and
 * its row is current while it is beside the list; a mention opens the channel's chat at the message and is marked
 * read. Above the tabs, the Friends entry (I3) opens the Friends page (`/friends`): how many friends are online and
 * how many requests wait on you, and the current row while that page is open.
 */
import { useCallback, useEffect, useId, useMemo, useRef, useState, type JSX, type ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import {
  Badge,
  Button,
  Icon,
  IconButton,
  ListRow,
  LoadState,
  Skeleton,
  Stack,
  Tabs,
  Text,
  tabElementId,
  useListFocus,
  useQueryLoadState,
  useToasts,
  useWidthRange,
  type LoadController,
  type RowActionsRequest,
  type TabItem,
} from '../../../kit';
import {
  dmGroupIdFromPath,
  inboxRows,
  inboxTabFromLocation,
  inboxTabPath,
  useDmConversations,
  useInboxMentions,
  type InboxRow,
  type InboxTab,
} from '../../../data/inbox';
import { useUnreadSummary, type InboxUnread } from '../../../data/unread';
import { FRIENDS_PATH, useFriendsSummary } from '../../../data/friends';
import { requestsLabel } from './friends/friendsModel';
import { useCurrentUser } from '../../../hooks/useCurrentUser';
import { LOUNGE_ROW_ATTRIBUTE, rememberActivatedRow } from '../../routeMemory';
import { DmRow, MentionRow, type MentionAction } from './inbox/InboxRows';
import { MentionActions } from './inbox/MentionActions';
import { useTouchFirst } from '../../../data/touchFirst';
import { NewDmSheetConnected } from './inbox/NewDmSheet';
import { FirstStep } from './inbox/firstStep';
import { useFirstStep } from './inbox/useFirstStep';
import { combineLoads, EMPTY, INBOX_TABS, inboxRowHref, TAB_LABEL } from './inbox/inboxModel';

function InboxSkeleton(): JSX.Element {
  return (
    <Stack gap="sm">
      {Array.from({ length: 6 }, (_, i) => (
        <Stack key={i} direction="row" gap="sm">
          <Skeleton shape="circle" size="md" />
          <Stack gap="xs" fill>
            <Skeleton shape="text" lines={2} />
          </Stack>
        </Stack>
      ))}
    </Stack>
  );
}

/** Marks a row's link for RouteFocus (`data-lounge-row`), one stable ref per key. */
function useRowMarkers(): (key: string) => (element: HTMLElement | null) => void {
  const refs = useRef(new Map<string, (element: HTMLElement | null) => void>());
  return useCallback((key: string) => {
    let ref = refs.current.get(key);
    if (!ref) {
      ref = (element) => element?.setAttribute(LOUNGE_ROW_ATTRIBUTE, key);
      refs.current.set(key, ref);
    }
    return ref;
  }, []);
}

export interface InboxLeftViewProps {
  tab: InboxTab;
  onTab(tab: InboxTab): void;
  counts: InboxUnread;
  rows: readonly InboxRow[];
  state: LoadController;
  /** For the rows' times; tests and stories pin it. */
  now: number;
  /** A row was chosen (it navigates by its link), by its key. */
  onActivate?(key: string): void;
  /** The row just chosen whose screen is still loading. */
  busyKey?: string | null;
  /** The conversation open beside the list (its route): its row is the current one. */
  currentDmId?: string | null;
  /** The header's "New message" button; absent: none (a story without the picker). */
  onNewMessage?(): void;
  /** The Mentions tab's "Mark all read"; absent elsewhere. */
  markAll?: { onClick(): void; disabled: boolean; loading: boolean };
  /** The Friends entry above the tabs; absent: none (a story of the list alone). */
  friends?: FriendsEntryProps;
  /** A new user's first step, above the rows in place of the empty state (a phone, which shows only this list). */
  firstStep?: ReactNode;
  /** A mention marked read or dismissed; absent: the rows have no actions. */
  onMentionAction?(id: string, action: MentionAction): void;
  /** Touch-first: the actions are behind a long press, not on hover. */
  touch?: boolean;
}

export interface FriendsEntryProps {
  /** Friends online now (idle included). */
  online: number;
  /** Requests waiting on you. */
  incoming: number;
  /** The Friends page is open: the entry is the current row. */
  current: boolean;
}

/** The inbox's Friends entry (the Friends mock-up): "Friends · 7 online", a badge for the requests waiting on you. */
export function FriendsEntry({ online, incoming, current }: FriendsEntryProps): JSX.Element {
  const label = [`${online} online`, incoming > 0 ? requestsLabel(incoming) : null].filter(Boolean).join(', ');
  return (
    <ListRow
      size="md"
      primary="Friends"
      leading={<Icon name="Users" size="sm" tone="inherit" />}
      trailing={
        <Stack direction="row" gap="sm">
          <Text variant="meta" tone="secondary">
            {`${online} online`}
          </Text>
          {incoming > 0 && <Badge count={incoming} tone="danger" label={requestsLabel(incoming)} />}
        </Stack>
      }
      trailingLabel={label}
      selected={current}
      strong
      href={`#${FRIENDS_PATH}`}
    />
  );
}

export function InboxLeftView({ tab, onTab, counts, rows, state, now, onActivate, busyKey = null, currentDmId = null, onNewMessage, markAll, friends, firstStep, onMentionAction, touch = false }: InboxLeftViewProps): JSX.Element {
  const [actionsFor, setActionsFor] = useState<{ id: string; request: RowActionsRequest } | null>(null);
  const openActions = useCallback((id: string, request: RowActionsRequest) => setActionsFor({ id, request }), []);
  const closeActions = useCallback(() => setActionsFor(null), []);
  const actionsRow = rows.find((row) => row.kind === 'mention' && row.mention.id === actionsFor?.id);
  const tabsId = useId();
  const range = useWidthRange();
  const panelId = `${tabsId}-panel`;
  const tabs = useMemo<TabItem[]>(() => {
    const count: Record<InboxTab, number> = { all: counts.total, messages: counts.directMessages, mentions: counts.mentions };
    return INBOX_TABS.map((id) => ({ id, label: TAB_LABEL[id], count: count[id] > 0 ? count[id] : undefined, panelId }));
  }, [counts, panelId]);
  const focusRows = useMemo(
    () => rows.map((row) => ({ id: row.key, label: row.kind === 'dm' ? (row.dm.name ?? 'Conversation') : row.mention.title, disabled: false })),
    [rows],
  );
  const list = useListFocus({ rows: focusRows, selected: null, onSelect: onActivate });
  // Dismissing the only row takes the list with it, and focus would fall to the body: give it to the tab. With
  // rows left the list hands it to one of them.
  const dismissedLast = useRef(false);
  const rowCount = useRef(rows.length);
  rowCount.current = rows.length;
  // Stable while `onMentionAction` is, so the memoised rows are not all redrawn when one comes or goes.
  const onRowAction = useMemo(
    () =>
      onMentionAction &&
      ((id: string, action: MentionAction) => {
        dismissedLast.current = action === 'dismiss' && rowCount.current === 1;
        onMentionAction(id, action);
      }),
    [onMentionAction],
  );
  useEffect(() => {
    if (rows.length > 0 || !dismissedLast.current) return;
    dismissedLast.current = false;
    const active = document.activeElement;
    if (active === null || active === document.body) document.getElementById(tabElementId(tabsId, tab))?.focus();
  }, [rows.length, tabsId, tab]);
  const marker = useRowMarkers();
  const empty = EMPTY[tab];

  return (
    <Stack gap="md">
      <Stack direction="row" gap="sm">
        <Stack fill gap="xs">
          <Text variant="title" as="h2">
            Inbox
          </Text>
        </Stack>
        {onNewMessage !== undefined && <IconButton icon="Pencil" label="New message" onClick={onNewMessage} />}
      </Stack>
      {friends !== undefined && <FriendsEntry {...friends} />}
      {/* Equal thirds only on a phone: in the 288 px island of compact and wide, three equal tabs with counts
          would overflow (the longest label sets each third), while their natural widths fit. */}
      <Tabs id={tabsId} label="Inbox" variant="segmented" fullWidth={range === 'phone'} tabs={tabs} value={tab} onChange={(id) => onTab(id as InboxTab)} />
      <div id={panelId} role="tabpanel" aria-labelledby={tabElementId(tabsId, tab)}>
        <Stack gap="sm">
          {markAll !== undefined && (
            <div>
              <Button variant="ghost" size="sm" onClick={markAll.onClick} disabled={markAll.disabled} loading={markAll.loading}>
                Mark all read
              </Button>
            </div>
          )}
          {firstStep}
          <LoadState
            state={state}
            label={TAB_LABEL[tab]}
            skeleton={<InboxSkeleton />}
            empty={
              firstStep !== undefined ? null : (
                <Stack gap="xs">
                  <Text variant="section" as="h3">
                    {empty.title}
                  </Text>
                  <Text variant="meta" tone="secondary" as="p">
                    {empty.body}
                  </Text>
                </Stack>
              )
            }
            errorTitle={tab === 'mentions' ? "Couldn't load mentions" : "Couldn't load your messages"}
          >
            <div {...list.listProps}>
              {rows.map((row) =>
                row.kind === 'dm' ? (
                  <DmRow
                    key={row.key}
                    dm={row.dm}
                    href={inboxRowHref(row)}
                    focus={list.rowFocus(row.key)}
                    marker={marker(row.key)}
                    now={now}
                    busy={row.key === busyKey}
                    selected={row.dm.id === currentDmId}
                  />
                ) : (
                  <MentionRow
                    key={row.key}
                    mention={row.mention}
                    href={inboxRowHref(row)}
                    focus={list.rowFocus(row.key)}
                    marker={marker(row.key)}
                    now={now}
                    busy={row.key === busyKey}
                    pointer={!touch}
                    onAction={onRowAction}
                    onOpenActions={onMentionAction === undefined ? undefined : openActions}
                  />
                ),
              )}
            </div>
          </LoadState>
          {actionsFor !== null && actionsRow?.kind === 'mention' && onRowAction !== undefined && (
            <MentionActions
              key={actionsFor.id}
              mention={actionsRow.mention}
              request={actionsFor.request}
              onAction={onRowAction}
              onClose={closeActions}
            />
          )}
        </Stack>
      </div>
    </Stack>
  );
}

const noDms = (data: unknown[]) => data.length === 0;

/** The clock for the rows' times: once a minute, so "Yesterday" turns over at midnight. */
function useMinuteClock(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, []);
  return now;
}

export function InboxLeft(): JSX.Element {
  const navigate = useNavigate();
  const { pathname, search } = useLocation();
  const tab = inboxTabFromLocation(pathname, search);
  // The conversation open beside the list (`/direct-messages/:id`), if any.
  const groupFromPath = dmGroupIdFromPath(pathname);
  const { user } = useCurrentUser();
  const { conversations, query: dmQuery } = useDmConversations();
  const { mentions, query: mentionsQuery, hasUnread, markRead, dismiss, markAllRead, isMarkingAllRead } = useInboxMentions();
  const toasts = useToasts();
  const onMentionAction = useCallback(
    (id: string, action: MentionAction) => {
      const [run, failed] = action === 'read' ? [markRead, "Couldn't mark it as read"] : [dismiss, "Couldn't dismiss it"];
      run(id).catch(() => toasts.show({ tone: 'danger', message: failed }));
    },
    [markRead, dismiss, toasts],
  );
  const { inbox } = useUnreadSummary();
  const friendsSummary = useFriendsSummary();
  const now = useMinuteClock();

  const dmLoad = useQueryLoadState(dmQuery, { notifyId: 'lounge-inbox-dms', resetKey: 'inbox', isEmpty: noDms });
  const mentionsLoad = useQueryLoadState(mentionsQuery, {
    notifyId: 'lounge-inbox-mentions',
    resetKey: 'inbox',
    isEmpty: () => false,
  });
  // A conversation's name leaves out the current user: until they load, the rows wait.
  const dmState: LoadController = user === undefined && dmLoad.status !== 'error' ? { ...dmLoad, status: 'loading' } : dmLoad;

  const rows = useMemo(
    () => inboxRows(tab, conversations, mentions),
    [tab, conversations, mentions],
  );
  const states = tab === 'all' ? [dmState, mentionsLoad] : tab === 'messages' ? [dmState] : [mentionsLoad];
  const state = combineLoads(states, rows.length > 0);

  // The row whose screen is loading, on the path it was tapped from (as the community's channel rows).
  const [pending, setPending] = useState<{ path: string; key: string } | null>(null);
  const busyKey = pending !== null && pending.path === pathname ? pending.key : null;
  const byKey = useMemo(() => new Map(rows.map((row) => [row.key, row])), [rows]);
  const onActivate = useCallback(
    (key: string) => {
      const row = byKey.get(key);
      if (row === undefined) return;
      rememberActivatedRow(pathname, key);
      // Opening it is not an action asked for: a refusal just leaves it unread.
      if (row.kind === 'mention' && !row.mention.read) markRead(row.mention.id).catch(() => undefined);
      if (inboxRowHref(row) !== undefined) setPending({ path: pathname, key });
    },
    [byKey, pathname, markRead],
  );
  useEffect(() => {
    if (busyKey === null) return undefined;
    const row = byKey.get(busyKey);
    const href = row === undefined ? undefined : inboxRowHref(row);
    const onHashChange = () => {
      if (window.location.hash !== href) setPending(null);
    };
    window.addEventListener('hashchange', onHashChange);
    return () => window.removeEventListener('hashchange', onHashChange);
  }, [busyKey, byKey]);

  const newUser = useFirstStep();
  const range = useWidthRange();
  const phone = range === 'phone';
  const touch = useTouchFirst(range);

  const [composing, setComposing] = useState(false);
  const closeComposer = useCallback(() => setComposing(false), []);
  const onTab = useCallback((next: InboxTab) => navigate(inboxTabPath(next), { replace: true }), [navigate]);

  return (
    <>
    <InboxLeftView
      onMentionAction={onMentionAction}
      touch={touch}
      onNewMessage={() => setComposing(true)}
      tab={tab}
      onTab={onTab}
      counts={inbox}
      rows={rows}
      state={state}
      now={now}
      onActivate={onActivate}
      busyKey={busyKey}
      firstStep={phone && newUser.show ? <FirstStep canCreate={newUser.canCreate} as="h3" /> : undefined}
      currentDmId={groupFromPath}
      friends={{ ...friendsSummary, current: pathname.replace(/\/+$/, '') === FRIENDS_PATH }}
      markAll={
        // Only over a list of mentions: an empty tab has nothing to mark.
        tab === 'mentions' && mentions.length > 0
          ? { onClick: () => void markAllRead(), disabled: !hasUnread || isMarkingAllRead, loading: isMarkingAllRead }
          : undefined
      }
    />
    <NewDmSheetConnected open={composing} onClose={closeComposer} />
    </>
  );
}
