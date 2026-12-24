/**
 * Edge-case fixture helpers for the "scale, navigation & lists" area
 * (stories in `src/stories/edge/nav/`, ids `edge-nav-*`).
 *
 * Everything here is deterministic (explicit ids + seeded RNG) and mirrors
 * real backend shapes/limits:
 *  - user `displayName` and `username` are capped at 32 chars by the backend
 *    (`update-profile.dto.ts` / `create-user.dto.ts`, username
 *    `[a-zA-Z0-9_-]+`), so "max length" names here are 32 chars, not 64;
 *  - community names cap at 100, descriptions at 500, channel names at 100;
 *  - avatar/banner fields are FILE IDS served by `/api/file/:id`. A "broken"
 *    image is a file id the file endpoint 404s on (what the real backend does
 *    for a deleted/missing file), handled by `navHandlers()`;
 *  - `/api/membership/community/:id` is cursor-paginated (`limit`, default
 *    100, `continuationToken` = last membership id, ordered by joinedAt asc)
 *    — `navHandlers()` implements that so 200+ member lists page like prod;
 *  - `/api/notifications` honours `limit` (default 50, cap 100), `offset`,
 *    `unreadOnly`; `total` is the page length, `unreadCount` the global count;
 *  - `/api/direct-messages` is sorted by last activity desc.
 */
import { http, HttpResponse, type HttpHandler } from 'msw';
import { createSpan } from '../../../__tests__/test-utils/factories';
import type {
  NotificationDto,
  NotificationListResponseDto,
  
} from '../../../api-client/types.gen';
import type { DirectMessageGroup } from '../../../types/direct-message.type';
import { SpanType } from '../../../types/message.type';
import { avatarFileId, } from '../avatars';
import { buildScenario } from '../builder';
import { timeAgo } from '../rng';
import { defineScreen, type DefineScreenOptions, type LadleStoryComponent } from '../screenStory';
import type { Scenario, ScenarioUser } from '../types';

// ── Odd names ──────────────────────────────────────────────────────────

/** Prefix for file ids the file endpoint 404s on (see `navHandlers`). */
export const BROKEN_FILE_PREFIX = 'nav-missing-file-';

export type AvatarKind = 'ok' | 'none' | 'broken';

interface OddPerson {
  displayName: string | null;
  username: string;
  avatar: AvatarKind;
  status?: string | null;
}

/** 32 chars = backend max for both displayName and username. */
export const MAX_DISPLAY_NAME = 'Maximilian Alexander Featherston'; // 32
export const MAX_USERNAME = 'maximilian_alexander_featherston'; // 32
export const NO_SPACES_NAME = 'Wolfeschlegelsteinhausenbergerdo'; // 32, no spaces

export const ODD_PEOPLE: OddPerson[] = [
  { displayName: MAX_DISPLAY_NAME, username: MAX_USERNAME, avatar: 'ok', status: 'On a very long walk through a very long list of things to do today, back later' },
  { displayName: NO_SPACES_NAME, username: 'wolfeschlegelsteinhausenbergerd', avatar: 'broken' },
  { displayName: 'ليلى عبد الرحمن الهاشمي', username: 'layla_hashemi', avatar: 'ok', status: 'مشغولة حاليا' },
  { displayName: 'נועה בן-דוד שטרנברג', username: 'noa_ben_david', avatar: 'none' },
  { displayName: '🦄✨🌈🔥💯🎉🚀👾', username: 'emoji_only', avatar: 'ok' },
  { displayName: '🎧 DJ Mixmaster 🎛️', username: 'dj_mixmaster', avatar: 'broken', status: '🎶🎶🎶' },
  { displayName: null, username: 'no_display_name_set_1234567890ab', avatar: 'none' },
  { displayName: 'x', username: 'x', avatar: 'none' },
  { displayName: 'Zoë Ångström-Øverli', username: 'zoe_angstrom', avatar: 'ok' },
  { displayName: '李小龍 (Bruce)', username: 'bruce_lee_fan', avatar: 'ok' },
  { displayName: 'ALLCAPSSHOUTINGUSERNAMEGUYYYYYYY', username: 'ALLCAPS_SHOUTING_USER_NAME_GUYYY', avatar: 'broken' },
  { displayName: 'مستخدم with mixed English text', username: 'mixed_rtl_ltr', avatar: 'none' },
];

function avatarFor(kind: AvatarKind, key: string, label: string): string | null {
  if (kind === 'none') return null;
  if (kind === 'broken') return `${BROKEN_FILE_PREFIX}${key}`;
  // The shared initials renderer slices by UTF-16 unit, which splits
  // astral-plane emoji into lone surrogates (URIError) — feed it only the
  // letters/digits of the label. The id is opaque either way.
  return avatarFileId(key, label.replace(/[^\p{L}\p{N}\s]/gu, '').trim() || '#');
}

function makeUser(id: string, p: OddPerson): ScenarioUser {
  return {
    id,
    username: p.username,
    displayName: p.displayName,
    avatarUrl: avatarFor(p.avatar, id, p.displayName ?? p.username),
    bannerUrl: null,
    lastSeen: null,
    bio: null,
    status: p.status ?? null,
    role: 'USER',
    email: `${id}@example.test`,
  };
}

/** The `ODD_PEOPLE` roster as scenario users (ids `nav-odd-N`). */
export function makeOddUsers(): ScenarioUser[] {
  return ODD_PEOPLE.map((p, i) => makeUser(`nav-odd-${i + 1}`, p));
}

function addUsers(scenario: Scenario, extra: ScenarioUser[]): ScenarioUser[] {
  const known = new Set([scenario.me.id, ...scenario.users.map((u) => u.id)]);
  return [...scenario.users, ...extra.filter((u) => !known.has(u.id))];
}

// ── Members ────────────────────────────────────────────────────────────

// ── Channels ───────────────────────────────────────────────────────────

export const LONG_CHANNEL_NAME =
  'this-is-a-really-long-channel-name-for-announcements-and-release-notes-and-other-important-stuff-ok'; // 100
const CHANNEL_WORDS = ['general', 'random', 'help', 'dev', 'design', 'ops', 'music', 'games', 'memes', 'jobs', 'books', 'pets', 'food', 'travel', 'crypto', 'art'];

/** Deterministic channel names: `count` text channel names, a few of them odd. */
export function makeChannelNames(count: number, opts: { odd?: boolean } = {}): string[] {
  const odd = opts.odd
    ? [LONG_CHANNEL_NAME, '📢-announcements-📢', 'نقاش-عام', 'שיחה-כללית', 'nospacesnohyphensjustaverylongchannelname']
    : [];
  return Array.from({ length: count }, (_, i) => {
    if (i === 0) return 'general';
    if (odd.length && i % 7 === 3) return odd[Math.floor(i / 7) % odd.length];
    return `${CHANNEL_WORDS[i % CHANNEL_WORDS.length]}-${Math.floor(i / CHANNEL_WORDS.length) + 1}`;
  });
}

// ── Communities ────────────────────────────────────────────────────────

// ── DMs ────────────────────────────────────────────────────────────────

const DM_LINES = [
  'ok sounds good',
  'did you see the thing I sent earlier? it has a really long preview line that should get truncated somewhere reasonable in the list',
  'lol',
  '👍',
  'can we move the call to tomorrow?',
  'مرحبا! كيف حالك اليوم؟',
  'שלום, מה שלומך?',
  'https://example.com/a/really/long/url/that/has/no/spaces/at/all/and/keeps/going/forever/and/ever',
];

// ── Notifications ──────────────────────────────────────────────────────

const NOTIF_TYPES: NotificationDto['type'][] = ['USER_MENTION', 'DIRECT_MESSAGE', 'THREAD_REPLY', 'CHANNEL_MESSAGE', 'SPECIAL_MENTION'];

/**
 * Replace notifications with `count` mixed-type ones (newest first), the
 * first `unread` of which are unread. Authors cycle through `authors`
 * (odd names included). Channel ones point at the first community's first
 * text channel; DM ones at the first DM group.
 */
export function withNotifications(scenario: Scenario, count: number, unread: number, authors: ScenarioUser[]): Scenario {
  const community = scenario.communities[0];
  const channel = community?.channels.find((c) => c.type === 'TEXT');
  const dm = scenario.dmGroups[0];
  const users = addUsers(scenario, authors);
  const notifications: NotificationDto[] = Array.from({ length: count }, (_, i) => {
    let type = NOTIF_TYPES[i % NOTIF_TYPES.length];
    if (type === 'DIRECT_MESSAGE' && !dm) type = 'USER_MENTION';
    const author = authors[i % authors.length];
    const isDm = type === 'DIRECT_MESSAGE';
    const text =
      type === 'SPECIAL_MENTION'
        ? '@everyone heads up: the server is going down for maintenance tonight at 22:00 UTC, save your work'
        : DM_LINES[i % DM_LINES.length];
    const spans =
      type === 'USER_MENTION'
        ? [createSpan({ type: SpanType.USER_MENTION, userId: scenario.me.id, text: `@${scenario.me.username}` }), createSpan({ text: ` ${text}` })]
        : [createSpan({ text })];
    return {
      id: `nav-notif-${i + 1}`,
      type,
      userId: scenario.me.id,
      messageId: `nav-notif-msg-${i + 1}`,
      channelId: isDm ? null : channel?.id ?? null,
      directMessageGroupId: isDm ? dm.id : null,
      communityId: isDm ? null : community?.id ?? null,
      authorId: author.id,
      parentMessageId: type === 'THREAD_REPLY' ? `nav-notif-parent-${i + 1}` : null,
      read: i >= unread,
      dismissed: false,
      createdAt: timeAgo(i * 11 + 1),
      author: { id: author.id, username: author.username, displayName: author.displayName, avatarUrl: author.avatarUrl },
      message: {
        spans: spans as never,
        id: `nav-notif-msg-${i + 1}`,
        channelId: isDm ? null : channel?.id ?? null,
        directMessageGroupId: isDm ? dm.id : null,
      },
    };
  });
  return { ...scenario, users, notifications };
}

// ── Friends ────────────────────────────────────────────────────────────

// ── Users (profile) ────────────────────────────────────────────────────

/** Add users to the scenario without attaching them anywhere (e.g. a profile target). */
export function withExtraUsers(scenario: Scenario, extra: ScenarioUser[]): Scenario {
  return { ...scenario, users: addUsers(scenario, extra) };
}

// ── Handlers ───────────────────────────────────────────────────────────

/**
 * Overrides for `makeHandlers` where the base handlers don't mirror the
 * backend closely enough for scale/odd-content stories (see module doc).
 */
function notFound() {
  return HttpResponse.json({ message: 'File not found', error: 'Not Found', statusCode: 404 }, { status: 404 });
}

export function navHandlers(scenario: Scenario): HttpHandler[] {
  return [
    // Fall through (return undefined) to the base file handler for every
    // id that isn't a deliberately broken one.
    http.get('/api/file/:id', ({ params }) =>
      String(params.id).startsWith(BROKEN_FILE_PREFIX) ? notFound() : undefined),
    http.get('/api/file/:id/thumbnail', ({ params }) =>
      String(params.id).startsWith(BROKEN_FILE_PREFIX) ? notFound() : undefined),

    http.get('/api/membership/community/:communityId', ({ params, request }) => {
      const url = new URL(request.url);
      const limit = Math.min(Number(url.searchParams.get('limit')) || 100, 500);
      const token = url.searchParams.get('continuationToken') || '';
      const all = scenario.membershipsByCommunity[String(params.communityId)] ?? [];
      const start = token ? all.findIndex((m) => m.id === token) + 1 : 0;
      const members = all.slice(start, start + limit);
      const continuationToken = members.length === limit ? members[members.length - 1].id : undefined;
      return HttpResponse.json({ members, continuationToken });
    }),

    http.get('/api/notifications', ({ request }) => {
      const url = new URL(request.url);
      const limit = Math.min(Number(url.searchParams.get('limit')) || 50, 100);
      const offset = Number(url.searchParams.get('offset')) || 0;
      const unreadOnly = url.searchParams.get('unreadOnly') === 'true';
      const source = unreadOnly ? scenario.notifications.filter((n) => !n.read) : scenario.notifications;
      const page = source.slice(offset, offset + limit);
      const response: NotificationListResponseDto = {
        notifications: page,
        total: page.length,
        unreadCount: scenario.notifications.filter((n) => !n.read).length,
      };
      return HttpResponse.json(response);
    }),

    http.get('/api/direct-messages', () => {
      const activity = (g: DirectMessageGroup) => new Date(g.lastMessage?.sentAt ?? g.createdAt).getTime();
      return HttpResponse.json([...scenario.dmGroups].sort((a, b) => activity(b) - activity(a)));
    }),
  ];
}

/** `defineScreen` + `navHandlers` prepended (before any story-specific extras). */
export function defineNavScreen(scenario: Scenario, path: string, options: DefineScreenOptions = {}): LadleStoryComponent {
  return defineScreen(scenario, path, {
    ...options,
    extraHandlers: [...(options.extraHandlers ?? []), ...navHandlers(scenario)],
  });
}

// ── Presets used by the edge-nav stories ───────────────────────────────


/** Base: the usual busy scenario, but a separate seed so it's independent of shared presets. */
export function navBase(): Scenario {
  return buildScenario({ seed: 'edge-nav', meOverrides: { role: 'OWNER' } });
}
