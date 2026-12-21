/**
 * The Inbox mock-up's conversations and mentions (lounge-canvas Inbox.dc.html): as view rows for the inbox island's
 * stories, and as MSW handlers (layered over `loungeCommunityHandlers`) for the frame stories that mount the real,
 * connected inbox on `/direct-messages` and `/notifications`.
 */
import { http, HttpResponse, type HttpHandler } from 'msw';
import type { DmConversation, InboxMention } from '../../data/inbox';
import { inboxRows, type InboxTab } from '../../data/inbox';
import type { InboxUnread } from '../../data/unread';
import { NOW } from './loungeCommunity';

const minutesAgo = (minutes: number, from = NOW) => new Date(from - minutes * 60_000).toISOString();

const dm = (id: string, overrides: Partial<DmConversation>): DmConversation => ({
  id,
  name: id,
  isGroup: false,
  people: [{ id: `u-${id}`, name: id, username: id, avatarFileId: null }],
  preview: null,
  at: minutesAgo(0),
  unread: 0,
  presence: 'offline',
  inCall: false,
  ...overrides,
});

export const DMS: DmConversation[] = [
  dm('gracie', { preview: 'bringing the good snacks friday', at: minutesAgo(0), presence: 'online' }),
  dm('squad', {
    name: 'dropbear, pri',
    isGroup: true,
    people: [
      { id: 'u-dropbear', name: 'dropbear', username: 'dropbear', avatarFileId: null },
      { id: 'u-pri', name: 'pri', username: 'pri', avatarFileId: null },
    ],
    preview: 'pri: squad up in 10',
    at: minutesAgo(126),
    unread: 4,
    presence: null,
  }),
  dm('mira', { name: 'Mira Okafor', preview: 'can you review the deck before standup?', at: minutesAgo(230), unread: 1, presence: 'online' }),
  dm('kwam3', { preview: 'gg', at: minutesAgo(60 * 24 + 30) }),
  dm('lan', {
    name: 'Friday LAN organisers',
    isGroup: true,
    people: [
      { id: 'u-chlo', name: 'chlo', username: 'chlo', avatarFileId: null },
      { id: 'u-tomatillo', name: 'tomatillo', username: 'tomatillo', avatarFileId: null },
      { id: 'u-aiko', name: 'aiko', username: 'aiko', avatarFileId: null },
    ],
    preview: 'chlo: see everyone on the 21st',
    at: minutesAgo(60 * 24 * 9),
    presence: null,
  }),
];

const mention = (id: string, overrides: Partial<InboxMention>): InboxMention => ({
  id,
  title: '',
  preview: '',
  author: null,
  at: minutesAgo(0),
  read: false,
  isMention: true,
  path: '/community/community-1/channel/ch-general?highlight=m',
  ...overrides,
});

export const MENTIONS: InboxMention[] = [
  mention('aiko', {
    title: 'aiko in #general',
    preview: '@alexk did you see the clip',
    author: { id: 'u-aiko', name: 'aiko', username: 'aiko', avatarFileId: null },
    at: minutesAgo(148),
  }),
  mention('jon', {
    title: 'Jon in #design-crit',
    preview: '@alex.kim thoughts on the spacing?',
    author: { id: 'u-jon', name: 'Jon', username: 'jon', avatarFileId: null },
    at: minutesAgo(315),
  }),
  mention('samira', {
    title: 'Samira replied in #lfg',
    preview: 'count me in for saturday',
    author: { id: 'u-samira', name: 'Samira', username: 'samira', avatarFileId: null },
    at: minutesAgo(60 * 30),
    read: true,
    isMention: false,
    path: '/community/community-1/channel/ch-lfg?highlight=m-samira&thread=m-samira',
  }),
];

/** The mock-up's counts: Messages 5, Mentions 4, All 9. */
export const COUNTS: InboxUnread = { directMessages: 5, mentions: 4, total: 9 };

export const rowsFor = (tab: InboxTab, dms = DMS, mentions = MENTIONS) => inboxRows(tab, dms, mentions);

/** A long list (an island that scrolls). */
export const manyDms = (count: number): DmConversation[] =>
  Array.from({ length: count }, (_, i) => dm(`friend${i + 1}`, { preview: `message number ${i + 1}`, at: minutesAgo(i * 47) }));

/** Long names and messages: they cut with an ellipsis. */
export const LONG_DMS: DmConversation[] = [
  dm('long', {
    name: 'Bartholomew Featherstonehaugh-Cholmondeley the Third',
    preview: 'this is a very long message that goes on and on about the plans for the weekend and who brings what',
    unread: 128,
    presence: 'online',
  }),
  dm('biggroup', {
    name: 'dropbear, pri, gracie + 14',
    isGroup: true,
    people: ['dropbear', 'pri', 'gracie', 'aiko'].map((name) => ({ id: `u-${name}`, name, username: name, avatarFileId: null })),
    preview: 'gracie: a long line from a big group, with many people in it, about nothing much at all really',
    inCall: true,
    presence: null,
  }),
];

// --- MSW: the same people behind the real hooks (alexk is `me`, as loungeCommunityHandlers) ---

const AT = '2026-01-01T00:00:00.000Z';
const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const memberOf = (id: string, username: string) => ({ id: `m-${id}`, userId: id, joinedAt: AT, user: { id, username, displayName: null, avatarUrl: null } });
const ME = memberOf('me', 'alexk');
const spans = (text: string) => [{ type: 'PLAINTEXT', text }];

const DM_GROUPS = [
  { id: 'dm-gracie', isGroup: false, name: null, createdAt: AT, members: [ME, memberOf('u-gracie', 'gracie')], lastMessage: { id: 'l1', authorId: 'u-gracie', sentAt: ago(1), spans: spans('bringing the good snacks friday') } },
  {
    id: 'dm-squad',
    isGroup: true,
    name: null,
    createdAt: AT,
    members: [ME, memberOf('u-dropbear', 'dropbear'), memberOf('u-pri', 'pri')],
    lastMessage: { id: 'l2', authorId: 'u-pri', sentAt: ago(30), spans: spans('squad up in 10') },
  },
  { id: 'dm-kwam3', isGroup: false, name: null, createdAt: AT, members: [ME, memberOf('u-kwam3', 'kwam3')], lastMessage: { id: 'l3', authorId: 'u-kwam3', sentAt: ago(60 * 26), spans: spans('gg') } },
];

const notification = (id: string, author: string, channelName: string, text: string, minutes: number, read = false) => ({
  id,
  type: 'USER_MENTION',
  channelName,
  userId: 'me',
  messageId: `msg-${id}`,
  channelId: 'ch-general',
  directMessageGroupId: null,
  communityId: 'community-1',
  authorId: `u-${author}`,
  parentMessageId: null,
  read,
  dismissed: false,
  createdAt: ago(minutes),
  author: { id: `u-${author}`, username: author, displayName: null, avatarUrl: null },
  message: { id: `msg-${id}`, spans: spans(text) },
});

const NOTIFICATIONS = [
  notification('n1', 'aiko', 'general', '@alexk did you see the clip', 12),
  notification('n2', 'samira', 'clips', '@alexk that one is yours', 200, true),
];

export const loungeInboxHandlers: HttpHandler[] = [
  http.get('/api/direct-messages', () => HttpResponse.json(DM_GROUPS)),
  http.get('/api/notifications', () =>
    HttpResponse.json({ notifications: NOTIFICATIONS, total: NOTIFICATIONS.length, unreadCount: 1 }),
  ),
  http.get('/api/read-receipts/unread-counts', () =>
    HttpResponse.json([
      { directMessageGroupId: 'dm-squad', unreadCount: 4, mentionCount: 0 },
      { channelId: 'ch-general', communityId: 'community-1', channelType: 'TEXT', unreadCount: 2, mentionCount: 1 },
    ]),
  ),
];
