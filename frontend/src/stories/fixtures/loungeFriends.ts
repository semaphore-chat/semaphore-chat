/**
 * The Friends mock-up's people (lounge-canvas `Friends*.dc.html`) as MSW handlers for the Friends page's stories:
 * friends on moss.social with their status lines (online and offline), the requests waiting either way, the people
 * blocked, and Add friend's search for "tom" with a match in every state. Times are relative to the real clock, as
 * the page reads it ("seen 2h ago", "3 days ago").
 */
import { delay, http, HttpResponse, type HttpHandler } from 'msw';
import type { FriendListItemDto, FriendshipWithUsersDto, PendingRequestsDto, UserEntity } from '../../api-client/types.gen';

export const FRIENDS_INSTANCE = 'moss.social';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const ago = (ms: number) => new Date(Date.now() - ms).toISOString();

export const person = (id: string, username: string, overrides: Partial<UserEntity> = {}): UserEntity => ({
  id,
  username,
  role: 'USER',
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: ago(5 * MINUTE),
  displayName: null,
  bio: null,
  status: null,
  ...overrides,
});

const friend = (user: UserEntity): FriendListItemDto => ({ ...user, friendshipId: `f-${user.id}` });

const ME = person('me', 'alexk');

/** The Online tab's seven (the mock-up's), and four more offline for All. */
export const FRIENDS: FriendListItemDto[] = [
  friend(person('u-aiko', 'aiko')),
  friend(person('u-chlo', 'chlo', { status: 'painting minis' })),
  friend(person('u-dropbear', 'dropbear', { status: 'back at 9' })),
  friend(person('u-gracie', 'gracie', { status: 'work tomorrow' })),
  friend(person('u-kwam3', 'kwam3')),
  friend(person('u-pri', 'pri', { status: 'downloading 40gb update' })),
  friend(person('u-mira', 'mira', { displayName: 'Mira Okafor', status: 'heads down till 6' })),
  friend(person('u-diego', 'diego', { displayName: 'Diego', lastSeen: ago(2 * HOUR) })),
  friend(person('u-noah', 'noahbody', { lastSeen: ago(26 * HOUR) })),
  friend(person('u-wren', 'wren', { status: 'on holiday until the 20th', lastSeen: ago(4 * DAY) })),
  friend(person('u-ola', 'ola', { lastSeen: null })),
];

export const ONLINE_IDS = ['u-aiko', 'u-chlo', 'u-dropbear', 'u-gracie', 'u-kwam3', 'u-pri', 'u-mira'];

const LONG_NAME = 'Maximilian Alexander von Extraordinarily-Long-Surname the Third';

export const LONG_FRIENDS: FriendListItemDto[] = [
  friend(
    person('u-long', 'maximilian_the_extraordinarily_long_username', {
      displayName: LONG_NAME,
      status: 'a status line that keeps going well past the end of the row so it has to be cut with an ellipsis somewhere',
    }),
  ),
  friend(person('u-unbroken', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa')),
  ...FRIENDS,
];

const request = (id: string, from: UserEntity, to: UserEntity, sentAgo: number): FriendshipWithUsersDto => ({
  id,
  userAId: from.id,
  userBId: to.id,
  status: 'PENDING',
  createdAt: ago(sentAgo),
  userA: from,
  userB: to,
});

const TOMATILLO = person('u-tomatillo', 'tomatillo');
const TOMMY = person('u-tommy', 'tommy_k');

export const PENDING: PendingRequestsDto = {
  received: [
    request('r-tomatillo', TOMATILLO, ME, 2 * HOUR),
    request('r-samira', person('u-samira', 'samira', { displayName: 'Samira' }), ME, DAY + HOUR),
  ],
  sent: [
    request('r-lowpoly', ME, person('u-lowpoly', 'lowpoly'), 3 * DAY),
    request('r-beanz', ME, person('u-beanz', 'beanz'), 5 * DAY),
    request('r-tommy', ME, TOMMY, 6 * DAY),
  ],
};

export const LONG_PENDING: PendingRequestsDto = {
  received: [request('r-long', person('u-long-r', 'maximilian_the_extraordinarily_long_username', { displayName: LONG_NAME }), ME, 40 * DAY), ...PENDING.received],
  sent: PENDING.sent,
};

export const BLOCKED: UserEntity[] = [person('u-troll', 'troll'), person('u-spam', 'free_nitro_bot', { displayName: 'Free Nitro' })];

/** Add friend's search for "tom": one who asked you, one you asked, one friend, two strangers. */
export const SEARCH: UserEntity[] = [
  TOMATILLO,
  person('u-tombraider', 'tomb.raider'),
  TOMMY,
  person('u-tomoko', 'tomoko'),
  person('u-atomic', 'atomic.ash'),
];

export interface FriendsData {
  friends?: FriendListItemDto[];
  online?: string[];
  /** Of the online ones, who is idle (still in the Online tab, with the away dot and "Idle"). */
  idle?: string[];
  pending?: PendingRequestsDto;
  blocked?: UserEntity[];
  search?: UserEntity[];
}

/** The page's endpoints on the given data (the mock-up's by default). */
export function loungeFriendsHandlers({
  friends = FRIENDS,
  online = ONLINE_IDS,
  idle = [],
  pending = PENDING,
  blocked = BLOCKED,
  search = SEARCH,
}: FriendsData = {}): HttpHandler[] {
  return [
    http.get('/api/friends', () => HttpResponse.json(friends)),
    http.get('/api/friends/requests', () => HttpResponse.json(pending)),
    http.get('/api/users/blocked', () => HttpResponse.json(blocked)),
    http.get('/api/users/search', () => HttpResponse.json(search)),
    http.get('/api/presence/users/bulk', () =>
      HttpResponse.json({ presence: Object.fromEntries(online.map((id) => [id, true])), idleUserIds: idle }),
    ),
    http.get('/api/instance/settings/public', () =>
      HttpResponse.json({
        name: FRIENDS_INSTANCE,
        registrationMode: 'INVITE_ONLY',
        maxFileSizeBytes: 25 * 1024 * 1024,
        gifSearchEnabled: false,
        passwordResetEnabled: true,
        desktopBrowserLogin: true,
        appBrowserLogin: true,
        deviceLinkNotes: true,
        encryptedDms: false,
        passwordSignIn: true,
        oidc: null,
      }),
    ),
  ];
}

/** A request that never answers: the page's loading face. */
export const pendingForever = (path: string): HttpHandler =>
  http.get(path, async () => {
    await delay('infinite');
    return HttpResponse.json([]);
  });

/** A request that fails: the page's error face. */
export const failing = (path: string): HttpHandler =>
  http.get(path, () => HttpResponse.json({ message: 'Server error' }, { status: 500 }));
