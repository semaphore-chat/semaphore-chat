/**
 * The inbox (design "Left island, inbox"): direct messages and mentions, as the left island reads
 * them. The socket handlers keep these queries and cache keys live. The tab counts are not here: they come from
 * `useUnreadSummary().inbox` (data/unread.ts), the one definition of the inbox count.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useMemo, useState } from 'react';
import { useMutation, useQuery, useQueryClient, type QueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  directMessagesControllerCreateDmGroupMutation,
  directMessagesControllerFindUserDmGroupsOptions,
  notificationsControllerDismissNotificationMutation,
  notificationsControllerGetNotificationsQueryKey,
  notificationsControllerGetUnreadCountQueryKey,
  notificationsControllerMarkAsReadMutation,
  readReceiptsControllerGetUnreadCountsQueryKey,
  userControllerSearchUsersOptions,
} from '../api-client/@tanstack/react-query.gen';
import type {
  DmGroupResponseDto,
  NotificationDto,
  NotificationListResponseDto,
  UnreadCountDto,
  UnreadCountResponseDto,
  UserControllerSearchUsersData,
} from '../api-client/types.gen';
import { VoiceSessionType } from '../contexts/VoiceContext';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useNotifications } from '../hooks/useNotifications';
import { useDebounce } from '../hooks/useDebounce';
import { useReadReceipts } from '../hooks/useReadReceipts';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { stripBidiOverrides } from '../utils/bidi';
import { handleNotificationRead } from '../socket-hub/handlers/notificationHandlers';
import { invalidateDmGroupQueries } from '../utils/queryInvalidation';
import { getDmHeaderName, getDmOtherUser } from '../utils/dmHelpers';
import { spansToText } from '../utils/mentionParser';
import { ENCRYPTED_MESSAGE, SEALED_NOTIFICATION_TEXT, SENT_AN_ATTACHMENT } from './chat/encryptionWords';
import { useEncryptedPreviews, type EncryptedPreview } from './chat/useEncryptedPreviews';
import { useBulkPresence } from './members';
import { bulkPresenceOf, type UserPresence } from './presence';

export type InboxTab = 'all' | 'messages' | 'mentions';

/** The inbox's two paths: `/direct-messages` (All, or `?tab=messages`) and `/notifications` (Mentions). */
export const INBOX_PATH = '/direct-messages';
export const MENTIONS_PATH = '/notifications';
export const INBOX_TAB_PARAM = 'tab';

/** Which tab a location shows. Pure. */
export function inboxTabFromLocation(pathname: string, search: string): InboxTab {
  if (pathname.replace(/\/+$/, '') === MENTIONS_PATH) return 'mentions';
  return new URLSearchParams(search).get(INBOX_TAB_PARAM) === 'messages' ? 'messages' : 'all';
}

/** The path (with its query) of a tab. Pure. */
export function inboxTabPath(tab: InboxTab): string {
  if (tab === 'mentions') return MENTIONS_PATH;
  return tab === 'messages' ? `${INBOX_PATH}?${INBOX_TAB_PARAM}=messages` : INBOX_PATH;
}

/** A conversation's route. */
export function dmConversationPath(dmGroupId: string): string {
  return `/direct-messages/${dmGroupId}`;
}

const DM_PATH = /^\/direct-messages\/([^/]+)\/?$/;

/** The conversation a path shows, or null when it is not a conversation's route. Pure. */
export function dmGroupIdFromPath(pathname: string): string | null {
  return DM_PATH.exec(pathname)?.[1] ?? null;
}

const ID = /^[A-Za-z0-9-]{1,64}$/;

/**
 * The old deep link `/direct-messages?group=<id>[&highlight=<message id>]` (notification clicks, the OS
 * notification, the call bar's way back) as the conversation's own route. Null when the search names no
 * conversation. Pure.
 */
export function legacyGroupRedirect(search: string): string | null {
  const params = new URLSearchParams(search);
  const group = params.get('group');
  if (group === null || !ID.test(group)) return null;
  const highlight = params.get('highlight');
  const query = highlight !== null && ID.test(highlight) ? `?highlight=${highlight}` : '';
  return `${dmConversationPath(group)}${query}`;
}

/** A message's words on one line (mentions as "@name", as the chat's reply banner), without bidi overrides. Pure. */
function plainText(spans: readonly unknown[] | undefined): string {
  return stripBidiOverrides(spansToText((spans ?? []) as Parameters<typeof spansToText>[0]))
    .replace(/\s+/g, ' ')
    .trim();
}

export interface DmPerson {
  id: string;
  /** The display name, else the username. */
  name: string;
  /** The @username, which `name` may not say (the picker's rows show it under the name). */
  username: string;
  avatarFileId: string | null;
}

export interface DmConversation {
  id: string;
  /** Null while it cannot be told yet (the current user still loading): the row shows a skeleton line. */
  name: string | null;
  isGroup: boolean;
  /** The other people, for the avatar (one for a 1:1). */
  people: readonly DmPerson[];
  /** The last message's words ("pri: squad up in 10" in a group, "Message" for one without words); null with none. */
  preview: string | null;
  /** The chat is encrypted: the icon stands before the preview. */
  encrypted?: boolean;
  /** When the last message was sent (else when the conversation was made), ISO. */
  at: string;
  unread: number;
  /** A 1:1's other person's presence (online, away when idle, offline); null for a group. */
  presence: UserPresence | null;
  /** Your call is in this conversation. */
  inCall: boolean;
}

const personName = (user: { username: string; displayName?: string | null }) => user.displayName || user.username;

export interface DmConversationContext {
  me: string | undefined;
  unread: (id: string) => number;
  presence: (userId: string) => UserPresence;
  callDmGroupId: string | null;
  /** Of encrypted DMs: whether this device holds it encrypted, and the last message's words where opened here. */
  encryption?: (group: DmGroupResponseDto) => EncryptedPreview;
}

/** A DM group as an inbox row. Pure. */
export function toDmConversation(group: DmGroupResponseDto, context: DmConversationContext): DmConversation {
  const { me } = context;
  const others = (group.members ?? []).filter((member) => member.user.id !== me).map((member) => member.user);
  const people = others.map((user) => ({ id: user.id, name: personName(user), username: user.username, avatarFileId: user.avatarUrl ?? null }));
  let preview: string | null = null;
  const last = group.lastMessage;
  if (last) {
    // Of an encrypted message the server's spans are only its stand-in
    const sealed = last.revision !== undefined;
    const words = sealed
      ? plainText(context.encryption?.(group).spans ?? []) ||
        (context.encryption?.(group).files ? SENT_AN_ATTACHMENT : ENCRYPTED_MESSAGE)
      : plainText(last.spans) || 'Message';
    const author = group.isGroup && last.authorId ? group.members.find((member) => member.user.id === last.authorId)?.user : undefined;
    const prefix = author === undefined ? '' : author.id === me ? 'You: ' : `${personName(author)}: `;
    preview = `${prefix}${words}`;
  }
  const other = getDmOtherUser(group, me);
  return {
    id: group.id,
    name: getDmHeaderName(group, me) ?? null,
    isGroup: group.isGroup,
    people,
    preview,
    ...(context.encryption?.(group).encrypted ? { encrypted: true } : {}),
    at: last?.sentAt ?? group.createdAt,
    unread: context.unread(group.id),
    presence: group.isGroup || other === undefined ? null : context.presence(other.id),
    inCall: context.callDmGroupId === group.id,
  };
}

export interface InboxMention {
  id: string;
  /** "aiko in #general", "aiko replied in #general", "aiko mentioned you". */
  title: string;
  /** The message's words, else what happened ("Mentioned you"). */
  preview: string;
  author: DmPerson | null;
  at: string;
  read: boolean;
  /** An @mention (user or @everyone/@here): the only kinds the Mentions count includes and reading the channel clears. */
  isMention: boolean;
  /**
   * The channel's route (its message jumped to, or its thread open), or a DM thread reply's conversation at the
   * thread's parent (the web's DM screen has no thread panel); null when the notification names neither.
   */
  path: string | null;
}

const TYPE_LINE: Record<string, string> = {
  USER_MENTION: 'Mentioned you',
  SPECIAL_MENTION: 'Mentioned everyone',
  CHANNEL_MESSAGE: 'New message',
  THREAD_REPLY: 'Replied in a thread',
};

/** A reply in a thread. In a DM or group, one that mentions you arrives as a `DIRECT_MESSAGE` with the parent. Pure. */
function isThreadReply(notification: NotificationDto): boolean {
  return notification.type === 'THREAD_REPLY' || (notification.type === 'DIRECT_MESSAGE' && !!notification.parentMessageId);
}

/**
 * Whether a notification belongs on the Mentions tab: a reply in a thread wherever it is (a conversation's unread
 * count skips replies, so no other tab has it), and everything else but what is from a DM or group, which is the
 * Messages tab's (the inbox count counts a DM once, design F5). Pure.
 */
export function isMentionNotification(notification: NotificationDto): boolean {
  if (isThreadReply(notification)) return true;
  return notification.type !== 'DIRECT_MESSAGE' && !notification.directMessageGroupId;
}

/** An encrypted message's notification carries only the server's fixed text. */
function mentionWords(notification: NotificationDto): string {
  const words = plainText(notification.message?.spans);
  return notification.directMessageGroupId && words === SEALED_NOTIFICATION_TEXT ? ENCRYPTED_MESSAGE : words;
}

/** A notification as a Mentions row. Pure. */
export function toInboxMention(notification: NotificationDto): InboxMention {
  const author = notification.author
    ? {
        id: notification.author.id,
        name: personName(notification.author),
        username: notification.author.username,
        avatarFileId: notification.author.avatarUrl ?? null,
      }
    : null;
  const who = author?.name ?? 'Someone';
  const where = notification.channelName ? `#${notification.channelName}` : null;
  const thread = isThreadReply(notification);
  const happened = thread ? 'THREAD_REPLY' : notification.type;
  let title: string;
  if (where === null) title = `${who} ${(TYPE_LINE[happened] ?? 'Notification').toLowerCase()}`;
  else title = thread ? `${who} replied in ${where}` : `${who} in ${where}`;
  let path: string | null = null;
  if (notification.communityId && notification.channelId) {
    const base = `/community/${notification.communityId}/channel/${notification.channelId}`;
    if (notification.parentMessageId) {
      // A thread reply, or any notification (a mention) about one: as every thread jump in the chat, the channel
      // at the parent, and its thread open. The reply itself isn't in the channel's timeline.
      path = `${base}?highlight=${notification.parentMessageId}&thread=${notification.parentMessageId}`;
    } else if (thread) path = base; // the parent is gone; the reply isn't in the channel's timeline
    else if (notification.messageId) path = `${base}?highlight=${notification.messageId}`;
    else path = base;
  } else if (notification.directMessageGroupId) {
    const base = dmConversationPath(notification.directMessageGroupId);
    path = notification.parentMessageId ? `${base}?highlight=${notification.parentMessageId}` : base;
  }
  return {
    id: notification.id,
    title,
    preview: mentionWords(notification) || (TYPE_LINE[happened] ?? 'Notification'),
    author,
    at: notification.createdAt,
    read: notification.read,
    isMention: notification.type === 'USER_MENTION' || notification.type === 'SPECIAL_MENTION',
    path,
  };
}

export type InboxRow = { kind: 'dm'; key: string; dm: DmConversation } | { kind: 'mention'; key: string; mention: InboxMention };

/** The rows a tab shows, newest first (All merges both). Pure. */
export function inboxRows(tab: InboxTab, dms: readonly DmConversation[], mentions: readonly InboxMention[]): InboxRow[] {
  const dmRows: InboxRow[] = tab === 'mentions' ? [] : dms.map((dm) => ({ kind: 'dm', key: `dm:${dm.id}`, dm }));
  const mentionRows: InboxRow[] =
    tab === 'messages' ? [] : mentions.map((mention) => ({ kind: 'mention', key: `mention:${mention.id}`, mention }));
  const at = (row: InboxRow) => Date.parse(row.kind === 'dm' ? row.dm.at : row.mention.at) || 0;
  return [...dmRows, ...mentionRows].sort((a, b) => at(b) - at(a));
}

/**
 * The time on a row, as Discord's lists show it: the clock today, "Yesterday", the day this year ("Nov 3"), else
 * with the year. Pure.
 */
export function inboxTime(iso: string, now: Date, locale?: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  const sameDay = (a: Date, b: Date) =>
    a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  if (sameDay(date, now)) return date.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' });
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (sameDay(date, yesterday)) return 'Yesterday';
  return date.toLocaleDateString(locale, {
    month: 'short',
    day: 'numeric',
    ...(date.getFullYear() === now.getFullYear() ? {} : { year: 'numeric' }),
  });
}

/** Your conversations, newest first in the rows; live via the DM, message, read-receipt and presence handlers. */
export function useDmConversations() {
  const query = useQuery(directMessagesControllerFindUserDmGroupsOptions());
  const { user } = useCurrentUser();
  const { unreadCount } = useReadReceipts();
  const presence = useBulkPresence((query.data?.length ?? 0) > 0);
  const { state: voice } = useVoiceConnection();
  const callDmGroupId = voice.isConnected && voice.contextType === VoiceSessionType.Dm ? (voice.currentDmGroupId ?? null) : null;
  const me = user?.id;
  const presenceData = presence.data;
  const encryption = useEncryptedPreviews(query.data);
  const conversations = useMemo(
    () =>
      (query.data ?? []).map((group) =>
        toDmConversation(group, {
          me,
          unread: unreadCount,
          presence: (id) => bulkPresenceOf(presenceData, id),
          callDmGroupId,
          encryption,
        }),
      ),
    [query.data, me, unreadCount, presenceData, callDmGroupId, encryption],
  );
  // The query itself, for a load face that keeps cached rows through a failed refetch (`useQueryLoadState`).
  return { conversations, query: query as UseQueryResult<DmGroupResponseDto[]> };
}

/** Whether the user's conversations are loaded and there are none. */
export function useNoConversations(): boolean {
  return useQuery(directMessagesControllerFindUserDmGroupsOptions()).data?.length === 0;
}

/** The caches one notification counts in: the list, the badge's count and the mention counts. */
const notificationKeys = () => [
  notificationsControllerGetNotificationsQueryKey(),
  notificationsControllerGetUnreadCountQueryKey(),
  readReceiptsControllerGetUnreadCountsQueryKey(),
];

/** Takes one notification off every cached list, counted out of the badge and mention counts if unread. */
function removeNotification(queryClient: QueryClient, id: string): void {
  // The read handler counts it out (and does nothing for a read one).
  handleNotificationRead({ notificationId: id }, queryClient);
  queryClient.setQueriesData<NotificationListResponseDto>({ queryKey: notificationsControllerGetNotificationsQueryKey() }, (old) =>
    old?.notifications.some((n) => n.id === id)
      ? { ...old, notifications: old.notifications.filter((n) => n.id !== id), total: old.total - 1 }
      : old,
  );
}

/** The badge's count, and the mention count of one channel or DM, as cached. */
function countsOf(queryClient: QueryClient, context: string | null | undefined) {
  const badge = queryClient.getQueryData<UnreadCountResponseDto>(notificationsControllerGetUnreadCountQueryKey())?.count;
  const mentions = queryClient
    .getQueryData<UnreadCountDto[]>(readReceiptsControllerGetUnreadCountsQueryKey())
    ?.find((c) => (c.channelId || c.directMessageGroupId) === context)?.mentionCount;
  return { badge: badge ?? 0, mentions: mentions ?? 0 };
}

/**
 * Applies a change to one notification at once, and returns how to take back just that: what arrived or changed
 * in the caches meanwhile stays.
 */
function applyUndoably(queryClient: QueryClient, id: string, apply: () => void, removes: boolean): () => void {
  const listKey = notificationsControllerGetNotificationsQueryKey();
  const had = queryClient.getQueriesData<NotificationListResponseDto>({ queryKey: listKey }).flatMap(([key, data]) => {
    const row = data?.notifications.find((n) => n.id === id);
    return row ? [{ key, row }] : [];
  });
  const context = had[0]?.row.channelId || had[0]?.row.directMessageGroupId;
  const before = countsOf(queryClient, context);
  apply();
  const after = countsOf(queryClient, context);

  return () => {
    // Whether this put the row back as it was: a refetch meanwhile has already done so, counts and all.
    let restored = false;
    for (const { key, row } of had) {
      queryClient.setQueryData<NotificationListResponseDto>(key, (old) => {
        if (!old) return old;
        const current = old.notifications.find((n) => n.id === id);
        const unreadAgain = !row.read && (current === undefined || current.read);
        let notifications = old.notifications;
        if (current === undefined) {
          // A dismissed row goes back in its place, newest first. A refused mark-read finds its row dismissed
          // since: that is the dismissal's to undo.
          if (!removes) return old;
          const at = notifications.findIndex((n) => Date.parse(n.createdAt) < Date.parse(row.createdAt));
          const index = at < 0 ? notifications.length : at;
          notifications = [...notifications.slice(0, index), row, ...notifications.slice(index)];
        } else if (unreadAgain) notifications = notifications.map((n) => (n.id === id ? { ...n, read: false } : n));
        else return old;
        restored ||= unreadAgain;
        return {
          ...old,
          notifications,
          total: old.total + (current === undefined ? 1 : 0),
          unreadCount: old.unreadCount + (unreadAgain ? 1 : 0),
        };
      });
    }
    if (!restored) return;
    if (before.badge > after.badge) {
      queryClient.setQueryData<UnreadCountResponseDto>(notificationsControllerGetUnreadCountQueryKey(), (old) =>
        old ? { count: old.count + 1 } : old,
      );
    }
    if (before.mentions > after.mentions) {
      queryClient.setQueryData<UnreadCountDto[]>(readReceiptsControllerGetUnreadCountsQueryKey(), (old) =>
        old?.map((c) => ((c.channelId || c.directMessageGroupId) === context ? { ...c, mentionCount: c.mentionCount + 1 } : c)),
      );
    }
  };
}

/**
 * Applies a change to the caches at once, before the server answers: a refusal takes it back. Either way they are
 * refetched afterwards.
 */
function optimistic(queryClient: QueryClient, apply: (id: string) => void, removes: boolean) {
  return {
    onMutate: async ({ path }: { path: { id: string } }) => {
      await Promise.all(notificationKeys().map((queryKey) => queryClient.cancelQueries({ queryKey })));
      return { undo: applyUndoably(queryClient, path.id, () => apply(path.id), removes) };
    },
    onError: (_error: unknown, _variables: unknown, context: { undo: () => void } | undefined) => context?.undo(),
    onSettled: () => {
      for (const queryKey of notificationKeys()) void queryClient.invalidateQueries({ queryKey });
    },
  };
}

/**
 * The Mentions tab's rows (the notifications query, limit 50), marking them read and dismissing
 * them. `markRead` and `dismiss` show at once and reject when the server refuses.
 */
export function useInboxMentions() {
  const { notifications, query, handleMarkAllAsRead, isMarkingAllRead } = useNotifications();
  const queryClient = useQueryClient();
  const { mutateAsync: readOne } = useMutation({
    ...notificationsControllerMarkAsReadMutation(),
    ...optimistic(queryClient, (id) => handleNotificationRead({ notificationId: id }, queryClient), false),
  });
  const { mutateAsync: dismissOne } = useMutation({
    ...notificationsControllerDismissNotificationMutation(),
    ...optimistic(queryClient, (id) => removeNotification(queryClient, id), true),
  });
  const markRead = useCallback(async (id: string) => void (await readOne({ path: { id } })), [readOne]);
  const dismiss = useCallback(async (id: string) => void (await dismissOne({ path: { id } })), [dismissOne]);
  const mentions = useMemo(
    () => (notifications as NotificationDto[]).filter(isMentionNotification).map(toInboxMention),
    [notifications],
  );
  return {
    mentions,
    query: query as UseQueryResult<NotificationListResponseDto>,
    hasUnread: mentions.some((mention) => !mention.read),
    markRead,
    dismiss,
    markAllRead: handleMarkAllAsRead,
    isMarkingAllRead,
  };
}

/** How long typing pauses before the people search runs (as the app's other searches). */
export const NEW_DM_SEARCH_DELAY_MS = 300;
const NEW_DM_SEARCH_LIMIT = 25;

export type NewDmSearchStatus = 'idle' | 'loading' | 'ready' | 'error';

/**
 * The "New message" people picker's data: a debounced search of the instance's people (you left out) and the
 * create call. A conversation with one person is a 1:1, with two or more a group (as the old dialog). A create
 * refreshes the conversation list; it resolves with the new conversation's id and rejects on failure, so the
 * caller keeps its selection.
 */
export function useNewDm() {
  const [text, setText] = useState('');
  const query = text.trim();
  const debounced = useDebounce(query, NEW_DM_SEARCH_DELAY_MS);
  const { user } = useCurrentUser();
  const search = useQuery({
    // The generated spec marks `communityId` as required, but the backend treats it as optional (instance-wide).
    ...userControllerSearchUsersOptions({ query: { q: debounced, limit: NEW_DM_SEARCH_LIMIT } as UserControllerSearchUsersData['query'] }),
    enabled: debounced.length >= 1,
  });
  const me = user?.id;
  const people = useMemo<DmPerson[]>(
    () =>
      (search.data ?? [])
        .filter((found) => found.id !== me)
        .map((found) => ({ id: found.id, name: personName(found), username: found.username, avatarFileId: found.avatarUrl ?? null })),
    [search.data, me],
  );
  let status: NewDmSearchStatus;
  if (query === '') status = 'idle';
  // A search that already has results keeps them while it refreshes in the background: only no data yet is loading.
  else if (query !== debounced || search.isPending) status = 'loading';
  else status = search.isError ? 'error' : 'ready';

  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...directMessagesControllerCreateDmGroupMutation(),
    onSuccess: () => invalidateDmGroupQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const create = useCallback(
    async (userIds: readonly string[]): Promise<string> => {
      const result = await mutateAsync({ body: { userIds: [...userIds], isGroup: userIds.length > 1 } });
      return result.id;
    },
    [mutateAsync],
  );
  const retry = useCallback(() => void search.refetch(), [search]);
  return { text, setText, status, people, retry, create, isCreating: mutation.isPending };
}
