/**
 * The text channel chat, read side (PR 10c-1, shell/lounge/screens/chat): the chat fixture's real
 * descriptor in the real frame, on the mock-ups' community (`fixtures/loungeCommunityHandlers.ts`) with a
 * conversation in #general. Only the hidden fixture reaches it in the app. At phone width a thread covers the chat;
 * at tablet width (compact) it is the right Sheet; at desktop width (wide) it is the right island beside the chat,
 * as are the pinned messages, and the header has no Back (PR 10e).
 *
 * States: a conversation (day and unread separators, a reply quote, an image and a file, reactions, a replies count,
 * a mention of the reader, a long unbroken word, a code block), light, a private channel, empty, loading, no
 * access (403), gone (404) and a load error with Try again.
 *
 * Write side (PR 10c-2a): the composer typing, with the mention list open, replying, and its three notices (no
 * permission, timed out, read-only); a message's actions Sheet on your own message, on someone else's (a plain
 * member), as a moderator (Pin and Delete), and without the right to react; editing in place; a failed send with
 * Retry; light variants of the main ones. The signed-in user is alexk (id `me`). Stories that need a press (the Sheet, Reply, Edit) make it themselves once the chat has loaded.
 *
 * Desktop input (PR 10e): at desktop width (wide, a mouse) the actions are a Menu, a right-click's at the pointer
 * (`WideContextMenu*`), a row has the hover and focus toolbar (`WideRowHover`), a reaction says who reacted
 * (`WideReactionTooltip`), and the header's More has the channel's notification level (`WideNotificationLevels`).
 * At phone and tablet width those stories show what a touch-first width keeps: the Sheet, and no toolbar or tooltip.
 */
import { useEffect, useRef, useState, type JSX } from 'react';
import { beginSlowmodeSend } from '../../data/slowmode';
import { http, HttpResponse, delay, type HttpHandler } from 'msw';
import { IncomingCallProvider } from '../../contexts/IncomingCallContext';
import { LOUNGE_CHAT_FIXTURE_PATH, LOUNGE_ROUTES, loungeChatFixturePath } from '../../shell/loungeRoutes';
import { LoungeFrame } from '../../shell/lounge/frame/LoungeFrame';
import type { ModeName } from '../../theme/derive/derivePalette';
import { defineComponent } from '../fixtures/componentStory';
import { KitFrameStage } from '../fixtures/kitStory';
import { ThemedStage } from '../fixtures/ThemedStage';
import type { Looks } from '../fixtures/looks';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { LOUNGE_COMMUNITY_ID, loungeCommunityHandlers } from '../fixtures/loungeCommunityHandlers';
import { ALL_CAPS, timedOutCaps, type Caps } from '../fixtures/channelPermissions';
import { composerDraftStorageKey } from '../../hooks/useComposerDraft';
import { RECENT_EMOJI_STORAGE_KEY } from '../../data/chat/useEmojiPicker';
import { showcaseGifHandlers } from '../fixtures/showcaseGifs';
import { threadCatchUp } from '../fixtures/threadCatchUp';
import { useRouterAt } from '../fixtures/useRouterAt';
import { deletePendingUpload, setPendingUpload, type PendingFile } from '../../utils/pendingUploadStore';

const chat = LOUNGE_ROUTES.find((route) => route.path === LOUNGE_CHAT_FIXTURE_PATH)!;
const CHANNEL = 'ch-general';

const PEOPLE: Record<string, { username: string; displayName: string | null }> = {
  me: { username: 'alexk', displayName: null },
  'u-aiko': { username: 'aiko', displayName: null },
  'u-dropbear': { username: 'dropbear', displayName: null },
  'u-gracie': { username: 'gracie', displayName: 'Gracie with a display name that is far too long for a phone' },
  'u-kwam3': { username: 'kwam3', displayName: null },
};

const DAY = 24 * 3_600_000;
const at = (daysAgo: number, minutes: number) => {
  const d = new Date(Date.now() - daysAgo * DAY);
  d.setHours(20, minutes, 0, 0);
  return d.toISOString();
};

const PICTURE_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 9"><rect width="16" height="9" fill="#6FB1F5"/><circle cx="8" cy="4.5" r="2.5" fill="#121214"/></svg>';

let seq = 0;
const message = (authorId: string, sentAt: string, spans: unknown[], extra: Record<string, unknown> = {}) => ({
  id: `m-${++seq}`,
  channelId: CHANNEL,
  directMessageGroupId: null,
  authorId,
  spans,
  attachments: [],
  reactions: [],
  sentAt,
  editedAt: null,
  deletedAt: null,
  pendingAttachments: 0,
  linkPreviews: null,
  replyCount: 0,
  lastReplyAt: null,
  pinned: false,
  pinnedAt: null,
  pinnedBy: null,
  parentMessageId: null,
  replyToId: null,
  replyTo: null,
  webhook: null,
  ...extra,
});
const text = (value: string, style: Record<string, unknown> = {}) => ({ type: 'PLAINTEXT', text: value, ...style });

const MESSAGES = [
  message('u-kwam3', at(1, 2), [text('ok that run was cursed, same time tomorrow?')]),
  message('u-kwam3', at(1, 3), [text('I am bringing snacks')]),
  message('u-dropbear', at(1, 40), [text('night all')]),
  message('u-aiko', at(0, 5), [text('read this one: '), text('https://docs.example.org/guide/raids', {})]),
  message('u-gracie', at(0, 9), [text('a long word that will not fit: supercalifragilisticexpialidociouslyunbreakablewordthatgoesonandon')], {
    reactions: [
      { emoji: '😂', userIds: ['me', 'u-aiko', 'u-kwam3'] },
      { emoji: '🔥', userIds: ['u-dropbear'] },
    ],
  }),
  message('u-aiko', at(0, 12), [{ type: 'CODE_BLOCK', text: 'const party = ["aiko", "kwam3", "dropbear"];\nparty.forEach((who) => invite(who, { at: "9pm", voice: "Squad Up" }));' }], {
    replyCount: 3,
  }),
  message('u-dropbear', at(0, 15), [text('yes, 9 sharp')], {
    replyToId: 'm-1',
    replyTo: { id: 'm-1', authorId: 'u-kwam3', sentAt: at(1, 2), deletedAt: null, spans: [text('ok that run was cursed, same time tomorrow?')] },
  }),
  message('u-kwam3', at(0, 16), [text('screens from last night')], {
    attachments: [
      { id: 'f-shot', filename: 'boss-fight.png', fileType: 'IMAGE', mimeType: 'image/png', size: 482_000, width: 1600, height: 900 },
      { id: 'f-log', filename: 'combat-log-with-a-long-file-name.txt', fileType: 'DOCUMENT', size: 12_400 },
    ],
  }),
  message('u-aiko', at(0, 18), [text('hey '), { type: 'USER_MENTION', userId: 'me', text: '@alexk' }, text(', you in?')], {
    editedAt: at(0, 19),
  }),
  message('me', at(0, 20), [text('on my way, bringing the headset')]),
];

/** A send of the reader's that did not go through (as the cache holds it after a refused send). */
const FAILED = message('me', at(0, 21), [text('did this one go through?')], { id: 'pending-story-1', clientId: 'pending-story-1', sendStatus: 'failed', sendError: 'Failed to send' });

const channelsPath = `/api/channels/community/${LOUNGE_COMMUNITY_ID}`;
const messagesPath = `/api/messages/channel/${CHANNEL}`;

/** The channel itself (its name for the composer's label and notices). */
const channelHandler = (channel: { preset?: string; name?: string; slowmodeSeconds?: number } = {}) =>
  http.get(`/api/channels/${CHANNEL}`, () =>
    HttpResponse.json({
      id: CHANNEL,
      name: channel.name ?? 'general',
      communityId: LOUNGE_COMMUNITY_ID,
      type: 'TEXT',
      isPrivate: false,
      createdAt: '2026-01-01T00:00:00.000Z',
      position: 0,
      slowmodeSeconds: channel.slowmodeSeconds ?? 0,
      preset: channel.preset ?? 'NORMAL',
    }),
  );

const chatHandlers: HttpHandler[] = [
  channelHandler(),
  http.get(messagesPath, () => HttpResponse.json({ messages: [...MESSAGES].reverse(), continuationToken: undefined })),
  http.get('/api/users/:id', ({ params }) => {
    // The signed-in user's own profile is the community fixture's (alexk, id `me`): not this route's.
    if (params.id === 'profile') return undefined;
    const person = PEOPLE[String(params.id)];
    return person ? HttpResponse.json({ id: params.id, avatarUrl: null, ...person }) : HttpResponse.json({}, { status: 404 });
  }),
  http.get('/api/file/:id/thumbnail', () => new HttpResponse(PICTURE_SVG, { headers: { 'Content-Type': 'image/svg+xml' } })),
  http.get('/api/read-receipts/unread-counts', () =>
    HttpResponse.json([
      {
        channelId: CHANNEL,
        communityId: LOUNGE_COMMUNITY_ID,
        channelType: 'TEXT',
        unreadCount: 3,
        mentionCount: 1,
        lastReadMessageId: MESSAGES[5].id,
      },
    ]),
  ),
];

/** Runs `steps` in order once each finds its element (polled, bounded): a story's own press after the chat loads. */
function useSteps(steps: readonly { find: () => HTMLElement | null; run: (el: HTMLElement) => void }[]): void {
  useEffect(() => {
    let step = 0;
    let tries = 0;
    const timer = setInterval(() => {
      const el = steps[step]?.find() ?? null;
      tries += 1;
      if (el !== null) {
        steps[step].run(el);
        step += 1;
        tries = 0;
      }
      if (step >= steps.length || tries > 100) clearInterval(timer);
    }, 100);
    return () => clearInterval(timer);
  }, [steps]);
}

const rowWith = (words: string) => () =>
  [...document.querySelectorAll<HTMLElement>('[role="article"]')].find((row) => row.textContent?.includes(words)) ?? null;
const buttonNamed = (name: string) => () =>
  [
    ...document.querySelectorAll<HTMLElement>(
      '[role="dialog"] button, [role="dialog"] [role="button"], [role="menu"] [role="menuitem"], [role="menu"] [role="menuitemradio"]',
    ),
  ].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name) ?? null;
const openActions = (words: string) => ({
  find: rowWith(words),
  run: (row: HTMLElement) => {
    row.focus();
    row.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  },
});
const press = (name: string) => ({ find: buttonNamed(name), run: (el: HTMLElement) => el.click() });
/** A right-click in the middle of the row (a mouse's: the Menu opens at the pointer). */
const rightClick = (words: string) => ({
  find: rowWith(words),
  run: (row: HTMLElement) => {
    const box = row.getBoundingClientRect();
    const at = { bubbles: true, cancelable: true, clientX: box.left + box.width / 3, clientY: box.top + box.height / 2 };
    row.dispatchEvent(new PointerEvent('pointerdown', { ...at, pointerType: 'mouse', button: 2 }));
    row.dispatchEvent(new MouseEvent('contextmenu', at));
  },
});
/** Focus on the row: its toolbar shows, as on hover. */
const focusRow = (words: string) => ({ find: rowWith(words), run: (row: HTMLElement) => row.focus() });
/** Keyboard focus on the row's first reaction: its tooltip says who reacted. */
const focusReaction = (words: string) => ({
  find: () => rowWith(words)()?.querySelector<HTMLElement>('button[aria-pressed]') ?? null,
  run: (chip: HTMLElement) => chip.focus(),
});
const headerMore = { find: () => document.querySelector<HTMLElement>('button[aria-label="More"]'), run: (el: HTMLElement) => el.click() };
const composerField = () => document.querySelector<HTMLTextAreaElement>('textarea[aria-label^="Message"]');
/** The caret to the end of the draft, so the mention list reads the word being typed. */
const caretToEnd = {
  find: composerField,
  run: (el: HTMLElement) => {
    const field = el as HTMLTextAreaElement;
    field.focus();
    field.setSelectionRange(field.value.length, field.value.length);
    // A key's release is when the field reads the caret (React's select event), as after typing the "@".
    field.dispatchEvent(new KeyboardEvent('keyup', { key: '@', bubbles: true }));
  },
};

function Frame({
  mode,
  draft,
  draftKey = `channel:${CHANNEL}`,
  search,
  steps = NO_STEPS,
  recent,
  extra,
  looks,
}: {
  looks?: Looks;
  /** Rendered beside the chat (it draws nothing). */
  extra?: JSX.Element;
  mode: ModeName;
  /** The emoji picker's recently used list (cleared when not given, so stories do not share it). */
  recent?: string[];
  draft?: string;
  draftKey?: string;
  /** A query the chat opens with (a cold `?thread=` link). */
  search?: string;
  steps?: Parameters<typeof useSteps>[0];
}): JSX.Element {
  // A draft in the composer's storage before it mounts (the sandbox clears drafts first).
  useState(() => {
    if (draft !== undefined) sessionStorage.setItem(composerDraftStorageKey(draftKey), draft);
    if (recent !== undefined) localStorage.setItem(RECENT_EMOJI_STORAGE_KEY, JSON.stringify(recent));
    else localStorage.removeItem(RECENT_EMOJI_STORAGE_KEY);
  });
  // The chat's own path (where its in-chat links lead), with the story's query: a press that opens a thread then
  // changes only the query, as in the app.
  const ready = useRouterAt(`${loungeChatFixturePath(LOUNGE_COMMUNITY_ID, CHANNEL)}${search ?? ''}`);
  useSteps(steps);
  return ready ? (
    <>
      <FrameOnly mode={mode} looks={looks} />
      {extra}
    </>
  ) : (
    <></>
  );
}

const NO_STEPS: Parameters<typeof useSteps>[0] = [];

function FrameOnly({ mode, looks }: { mode: ModeName; looks?: Looks }): JSX.Element {
  const root = useRef<HTMLDivElement>(null);
  const screen = (
    <IncomingCallProvider>
      <div ref={root} style={{ display: 'contents' }}>
        <LoungeFrame
          choice={{ route: chat, params: { communityId: LOUNGE_COMMUNITY_ID, channelId: CHANNEL } }}
          rootRef={root}
        />
      </div>
    </IncomingCallProvider>
  );
  return looks ? <ThemedStage looks={looks}>{screen}</ThemedStage> : <KitFrameStage mode={mode}>{screen}</KitFrameStage>;
}

const story = (
  options: {
    mode?: ModeName;
    handlers?: HttpHandler[];
    draft?: string;
    draftKey?: string;
    search?: string;
    steps?: Parameters<typeof useSteps>[0];
    recent?: string[];
    extra?: JSX.Element;
    looks?: Looks;
  } = {},
) =>
  defineComponent(
    bigCommunityScenario,
    () => <Frame mode={options.mode ?? 'dark'} draft={options.draft} draftKey={options.draftKey} search={options.search} steps={options.steps} recent={options.recent} extra={options.extra} looks={options.looks} />,
    {
    maxWidth: false,
    // First match wins: the story's own, then the chat's, then the community's.
    extraHandlers: [...(options.handlers ?? []), ...chatHandlers, ...loungeCommunityHandlers],
    },
  );

const failWith = (status: number) =>
  http.get(messagesPath, () => HttpResponse.json({ statusCode: status, message: 'nope' }, { status }));

/** A theme with a two-color frame behind the islands. */
export const ThemeGradient = story({ looks: { darkTheme: 'northern-lights' } });

/** A light theme with a gradient frame. */
export const ThemeGradientLight = story({ looks: { mode: 'light', lightTheme: 'sherbet' } });

/** A high contrast theme: outlined islands and stronger text. */
export const ThemeHighContrast = story({ looks: { mode: 'light', lightTheme: 'permanent-marker' } });

/* One ordinary chat in every named theme, one story each, so the UI review shows them all. */
export const ThemeMidnightChat = story({ looks: { darkTheme: 'midnight' } });
export const ThemeBlueHourChat = story({ looks: { darkTheme: 'blue-hour' } });
export const ThemeLightsOutChat = story({ looks: { darkTheme: 'lights-out' } });
export const ThemeGlowStickChat = story({ looks: { darkTheme: 'glow-stick' } });
export const ThemeEmberChat = story({ looks: { darkTheme: 'ember' } });
export const ThemeCherryColaChat = story({ looks: { darkTheme: 'cherry-cola' } });
export const ThemeEspressoChat = story({ looks: { darkTheme: 'espresso' } });
export const ThemePineChat = story({ looks: { darkTheme: 'pine' } });
export const ThemeDeepSeaChat = story({ looks: { darkTheme: 'deep-sea' } });
export const ThemeNorthernLightsChat = story({ looks: { darkTheme: 'northern-lights' } });
export const ThemeLastCallChat = story({ looks: { darkTheme: 'last-call' } });
export const ThemeArcadeChat = story({ looks: { darkTheme: 'arcade' } });
export const ThemeGraphiteChat = story({ looks: { darkTheme: 'graphite' } });
export const ThemeThunderChat = story({ looks: { darkTheme: 'thunder' } });
export const ThemeOldPennyChat = story({ looks: { darkTheme: 'old-penny' } });
export const ThemeSwampChat = story({ looks: { darkTheme: 'swamp' } });
export const ThemeGrapeSodaChat = story({ looks: { darkTheme: 'grape-soda' } });
export const ThemeChalkboardChat = story({ looks: { darkTheme: 'chalkboard' } });
export const ThemeFreshPaintChat = story({ looks: { mode: 'light', lightTheme: 'fresh-paint' } });
export const ThemeNewsprintChat = story({ looks: { mode: 'light', lightTheme: 'newsprint' } });
export const ThemeFireTruckChat = story({ looks: { mode: 'light', lightTheme: 'fire-truck' } });
export const ThemeLemonadeChat = story({ looks: { mode: 'light', lightTheme: 'lemonade' } });
export const ThemeTaxiChat = story({ looks: { mode: 'light', lightTheme: 'taxi' } });
export const ThemeMintChipChat = story({ looks: { mode: 'light', lightTheme: 'mint-chip' } });
export const ThemeMatchaChat = story({ looks: { mode: 'light', lightTheme: 'matcha' } });
export const ThemePeachChat = story({ looks: { mode: 'light', lightTheme: 'peach' } });
export const ThemeBubblegumChat = story({ looks: { mode: 'light', lightTheme: 'bubblegum' } });
export const ThemeBeachDayChat = story({ looks: { mode: 'light', lightTheme: 'beach-day' } });
export const ThemeSherbetChat = story({ looks: { mode: 'light', lightTheme: 'sherbet' } });
export const ThemePoolPartyChat = story({ looks: { mode: 'light', lightTheme: 'pool-party' } });
export const ThemeCloudyChat = story({ looks: { mode: 'light', lightTheme: 'cloudy' } });
export const ThemeLilacChat = story({ looks: { mode: 'light', lightTheme: 'lilac' } });
export const ThemePermanentMarkerChat = story({ looks: { mode: 'light', lightTheme: 'permanent-marker' } });

/** A conversation in #general: day and unread separators, quote, image and file, reactions, replies, a mention of you. */
export const Phone = story();

/** The same, light. */
export const PhoneLight = story({ mode: 'light' });

/** A private channel: the lock in the header (its members are the channel's own, in the Members Sheet). */
const privateHandlers: HttpHandler[] = [
    http.get(channelsPath, () =>
      HttpResponse.json([
        {
          id: CHANNEL,
          name: 'staff-only-with-a-name-long-enough-to-truncate',
          communityId: LOUNGE_COMMUNITY_ID,
          type: 'TEXT',
          isPrivate: true,
          createdAt: '2026-01-01T00:00:00.000Z',
          position: 0,
          slowmodeSeconds: 0,
          preset: 'NORMAL',
        },
      ]),
    ),
    http.get(`/api/channel-membership/channel/${CHANNEL}`, () =>
      HttpResponse.json(
        ['me', 'u-aiko'].map((id) => ({
          id: `cm-${id}`,
          userId: id,
          channelId: CHANNEL,
          joinedAt: '2026-01-01T00:00:00.000Z',
          user: { id, avatarUrl: null, status: null, lastSeen: null, ...PEOPLE[id] },
        })),
      ),
    ),
  ];

export const PrivateChannel = story({ handlers: privateHandlers });

/** A reply to a webhook's post: the quote has no author and reads the webhook's name (a long one, cut) and "(APP)". */
const webhook = { id: 'wh-ci', name: 'Continuous integration bot for the release branch', avatarUrl: null };
const HOOKED = [
  message('', at(0, 1), [text('Build 42 failed on main')], { id: 'm-hook', authorId: null, webhook }),
  message('u-aiko', at(0, 2), [text('looking')], {
    replyToId: 'm-hook',
    replyTo: { id: 'm-hook', authorId: null, webhook, sentAt: at(0, 1), deletedAt: null, spans: [text('Build 42 failed on main')] },
  }),
];
export const WebhookQuote = story({
  handlers: [http.get(messagesPath, () => HttpResponse.json({ messages: [...HOOKED].reverse(), continuationToken: undefined }))],
});

/** No messages yet. */
export const Empty = story({ handlers: [http.get(messagesPath, () => HttpResponse.json({ messages: [], continuationToken: undefined }))] });

/**
 * Forty short numbered messages in two pages, as the server sends them (25, newest first, then the rest; the older
 * page loads near the top). More than a phone or a tablet shows: the list opens at the newest. The rows fit one line
 * even on a phone, so a width change resizes only the list, not its rows: what browser-tests/chat-resize.spec.ts
 * uses to check that the list keeps the reader's place when it changes height (#921).
 */
const NUMBERED = Array.from({ length: 40 }, (_, i) =>
  message(['u-kwam3', 'u-aiko', 'u-dropbear'][i % 3], at(0, i), [text(`numbered message ${i + 1}`)]),
);
export const ManyMessages = story({
  handlers: [
    http.get(messagesPath, ({ request }) => {
      const older = new URL(request.url).searchParams.get('continuationToken') === 'page-2';
      const newestFirst = [...NUMBERED].reverse();
      return HttpResponse.json(
        older ? { messages: newestFirst.slice(25), continuationToken: undefined } : { messages: newestFirst.slice(0, 25), continuationToken: 'page-2' },
      );
    }),
  ],
});

/** An older page that fails: the loaded messages stay, with the failure and a retry over their top. */
export const OlderPageFailed = story({
  handlers: [
    http.get(messagesPath, ({ request }) =>
      new URL(request.url).searchParams.get('continuationToken') === 'page-2'
        ? HttpResponse.json({ statusCode: 500, message: 'nope' }, { status: 500 })
        : HttpResponse.json({ messages: [...NUMBERED].reverse().slice(0, 4), continuationToken: 'page-2' }),
    ),
  ],
});

/** The reader's own message with files on their way: one uploading, one finishing, one failed, one waiting. */
const uploadFile = (localId: string, name: string, patch: Partial<PendingFile>): PendingFile => ({
  localId,
  file: new File([], name),
  name,
  size: 4_200_000,
  mimeType: 'application/pdf',
  previewUrl: null,
  status: 'waiting',
  progress: 0,
  fileId: null,
  error: null,
  ...patch,
});

function Uploading(): null {
  useEffect(() => {
    const own = MESSAGES.find((m) => m.authorId === 'me')!;
    setPendingUpload({
      clientId: 'pending-story-uploads',
      messageId: own.id,
      hasText: true,
      files: [
        uploadFile('f0', 'match-recording.pdf', { status: 'uploading', progress: 0.4 }),
        uploadFile('f1', 'notes.pdf', { status: 'attaching', progress: 1 }),
        uploadFile('f2', 'bracket.pdf', { status: 'failed', error: 'Network error while uploading' }),
        uploadFile('f3', 'a-very-long-file-name-that-does-not-fit-on-a-phone-screen.pdf', {}),
      ],
    });
    return () => deletePendingUpload('pending-story-uploads');
  }, []);
  return null;
}
export const UploadTiles = story({ extra: <Uploading /> });

/** A jump (search, pin, notification) to a message that was deleted: the app's notice says so. */
export const JumpToDeleted = story({
  search: '?highlight=deleted-message',
  handlers: [
    http.get(`/api/messages/channel/${CHANNEL}/around/:messageId`, () =>
      HttpResponse.json({ statusCode: 404, message: 'Message not found' }, { status: 404 }),
    ),
  ],
});

/** Forty messages, the first of which were read: the unread divider is above the view, so the bar shows. */
const unreadCounts = (lastReadMessageId: string, unreadCount: number) =>
  http.get('/api/read-receipts/unread-counts', () =>
    HttpResponse.json([
      { channelId: CHANNEL, communityId: LOUNGE_COMMUNITY_ID, channelType: 'TEXT', unreadCount, mentionCount: 0, lastReadMessageId },
    ]),
  );
/** Mark as read sends its read mark; without an answer the bar comes back with a toast. */
const markReadHandler = http.post('/api/read-receipts/mark-read', () => HttpResponse.json({}));
const numberedHandler = http.get(messagesPath, () => HttpResponse.json({ messages: [...NUMBERED].reverse(), continuationToken: undefined }));

/** The first unread message is above the view: "34 new messages since …" over the list. */
export const UnreadAbove = story({ handlers: [numberedHandler, markReadHandler, unreadCounts(NUMBERED[5].id, 34)] });

/** The same, light. */
export const UnreadAboveLight = story({ mode: 'light', handlers: [numberedHandler, markReadHandler, unreadCounts(NUMBERED[5].id, 34)] });

/** The first unread message is older than what is loaded: the count alone, and a press loads the window around it. */
export const UnreadNotLoaded = story({
  handlers: [
    http.get(messagesPath, ({ request }) =>
      // The newest twenty; the older page asked for near the top stays empty, so the last read one is never loaded.
      HttpResponse.json(
        new URL(request.url).searchParams.get('continuationToken') === 'older'
          ? { messages: [], continuationToken: undefined }
          : { messages: NUMBERED.slice(-20).reverse(), continuationToken: 'older' },
      ),
    ),
    http.get(`${messagesPath}/around/:messageId`, () =>
      HttpResponse.json({ messages: NUMBERED.slice(0, 30).reverse(), newerContinuationToken: 'newer' }),
    ),
    markReadHandler,
    unreadCounts(NUMBERED[5].id, 34),
  ],
});

/** Still loading the messages: skeleton rows. */
export const Loading = story({
  handlers: [
    http.get(messagesPath, async () => {
      await delay('infinite');
      return HttpResponse.json({ messages: [] });
    }),
  ],
});

/** The server says the reader cannot see this channel (403). */
export const NoAccess = story({ handlers: [failWith(403)] });

/** The channel is gone (404). */
export const Gone = story({ handlers: [failWith(404)] });

/** Any other failure: Try again. */
export const LoadError = story({ handlers: [failWith(500)] });

// --- The channel's type (PR 10c-2b) ---

/** The community's list with this channel as a voice room. */
const voiceListHandler = http.get(channelsPath, () =>
  HttpResponse.json([
    {
      id: CHANNEL,
      name: 'Squad Up',
      communityId: LOUNGE_COMMUNITY_ID,
      type: 'VOICE',
      isPrivate: false,
      createdAt: '2026-01-01T00:00:00.000Z',
      position: 0,
      slowmodeSeconds: 0,
      preset: 'NORMAL',
    },
  ]),
);

/**
 * A voice channel has no chat: a plain state with Back. On the real route the shell shows the old call view as soon as
 * the chat notes the channel; this is what shows on the fixture, or for that moment.
 */
export const VoiceChannel = story({ handlers: [voiceListHandler] });

/** The same, light. */
export const VoiceChannelLight = story({ mode: 'light', handlers: [voiceListHandler] });

/** The community's channel list failed: the chat says so with Try again (nothing it could write to). */
export const ChannelListFailed = story({
  handlers: [http.get(channelsPath, () => HttpResponse.json({ statusCode: 500, message: 'nope' }, { status: 500 }))],
});

// --- Write side (PR 10c-2a) ---

/** The channel's capabilities for the reader (`useComposerAvailability`, reactions), and its name and preset. */
const capsHandlers = (caps: Partial<Caps>, channel: { preset?: string; name?: string; slowmodeSeconds?: number } = {}): HttpHandler[] => [
  http.get(`/api/channels/community/${LOUNGE_COMMUNITY_ID}/permissions/me`, () =>
    HttpResponse.json({ communityId: LOUNGE_COMMUNITY_ID, channels: [{ channelId: CHANNEL, ...ALL_CAPS, ...caps }] }),
  ),
  channelHandler(channel),
];

/** The channel's list and its own record with a slow mode on. */
const slowmodeHandlers = (slowmodeSeconds: number): HttpHandler[] => [
  http.get(channelsPath, () =>
    HttpResponse.json([
      {
        id: CHANNEL,
        name: 'general',
        communityId: LOUNGE_COMMUNITY_ID,
        type: 'TEXT',
        isPrivate: false,
        createdAt: '2026-01-01T00:00:00.000Z',
        position: 0,
        slowmodeSeconds,
        preset: 'NORMAL',
      },
    ]),
  ),
  channelHandler({ slowmodeSeconds }),
];

/** The composer's Send button (the conversation's, not a thread's while one is open). */
const sendComposerIn = (scope: string) => ({
  find: () => document.querySelector<HTMLElement>(`${scope} button[aria-label="Send message"]`),
  run: (el: HTMLElement) => el.click(),
});
const sendComposer = sendComposerIn('');
const sendThreadComposer = sendComposerIn('[data-chat-thread]');

/** Typing: a draft in the field (Send is available). */
export const ComposerTyping = story({ draft: 'same time tomorrow? I can host' });

/**
 * Slow mode is on and a send is in flight: the line over the field holds the channel and counts down. The fake
 * socket never acks, so the wait stays at the full gap (not a clock-dependent countdown in a screenshot).
 */
export const ComposerSlowmode = story({
  handlers: slowmodeHandlers(60),
  draft: 'same time tomorrow? I can host',
  steps: [sendComposer],
});

/** A send that was delivered just now: the store is told, as the send hooks do when the server acks. */
function DeliveredSend(): null {
  useEffect(() => beginSlowmodeSend(CHANNEL)({ success: true }), []);
  return null;
}

/**
 * The wait after a delivered send: the line counts down and Send is unavailable (no spinner). Ten minutes, so the
 * line reads the same for the first minute.
 */
export const ComposerSlowmodeWaiting = story({
  handlers: slowmodeHandlers(600),
  draft: 'same time tomorrow? I can host',
  extra: <DeliveredSend />,
});

/** The same at phone width. */
export const ComposerSlowmodePhone = story({
  handlers: slowmodeHandlers(60),
  draft: 'same time tomorrow? I can host',
  steps: [sendComposer],
});
ComposerSlowmodePhone.meta = { viewports: ['phone', 'phone-small'] };

/** Typing a mention: the suggestion list over the conversation (@here, @channel, the people), the first highlighted. */
export const ComposerMentionList = story({ draft: 'hey @', steps: [caretToEnd] });

/** The same, light. */
export const ComposerMentionListLight = story({ mode: 'light', draft: 'hey @', steps: [caretToEnd] });

/** Replying: the banner names who, with a line of the original; Escape cancels. */
export const ComposerReply = story({ steps: [openActions('you in?'), press('Reply')] });

/** No permission to post: the notice in the field's place. */
export const ComposerNoPermission = story({ handlers: capsHandlers({ post: false, attach: false }) });

/** Timed out: the time left. */
export const ComposerTimedOut = story({
  handlers: capsHandlers(timedOutCaps(new Date(Date.now() + 4 * 60_000).toISOString())),
});

/** A read-only channel: who may post. */
export const ComposerReadOnly = story({
  handlers: capsHandlers({ post: false, attach: false, postingRoleNames: ['Moderator', 'Community Admin'] }, { preset: 'ANNOUNCEMENT', name: 'announcements' }),
});

/** Your own message's actions: the quick reactions, Reply, Edit, Copy and Delete (no Pin: a plain member). */
export const ActionsOwnMessage = story({ steps: [openActions('bringing the headset')] });

/** Someone else's message, as a plain member: the quick reactions, Reply and Copy (no Pin, no Delete). */
export const ActionsSomeoneElses = story({ steps: [openActions('you in?')] });

/** The reader's roles in this channel may delete and pin others' messages (a moderator). */
const moderatorHandlers: HttpHandler[] = [
  http.get(`/api/roles/my/channel/${CHANNEL}`, () =>
    HttpResponse.json({
      resourceType: 'CHANNEL',
      userId: 'me',
      resourceId: CHANNEL,
      roles: [{ id: 'r-mod', name: 'Moderator', actions: ['DELETE_MESSAGE', 'PIN_MESSAGE', 'UNPIN_MESSAGE'] }],
    }),
  ),
];

/** Someone else's message, as a moderator: the quick reactions, Reply, Pin, Copy and Delete. */
export const ActionsModerator = story({ handlers: moderatorHandlers, steps: [openActions('you in?')] });

/** Without the right to react (and no posting): no quick reactions. */
export const ActionsNoPermissions = story({
  handlers: capsHandlers({ react: false, post: false, attach: false }),
  steps: [openActions('you in?')],
});

/** Delete asks first. */
export const ActionsDeleteConfirm = story({ steps: [openActions('bringing the headset'), press('Delete message')] });

/** Editing your message in place: the inline composer in save mode. */
export const EditingInPlace = story({ steps: [openActions('bringing the headset'), press('Edit message')] });

/** The server's message limit set low, so a story's draft reaches it (the counter shows in the last tenth). */
const limitHandlers = (maxMessageLength: number): HttpHandler[] => [
  http.get('/api/instance/settings/public', () =>
    HttpResponse.json({ name: 'Couch Co-op', registrationMode: 'INVITE_ONLY', maxFileSizeBytes: 25 * 1024 * 1024, maxMessageLength, gifSearchEnabled: false }),
  ),
];

/** A draft near the message limit: the characters left beside Send. */
export const ComposerNearLimit = story({ handlers: limitHandlers(40), draft: 'same time tomorrow? I can host again' });

/** A draft over the limit: the negative count in the danger colour, Send off. */
export const ComposerOverLimit = story({ handlers: limitHandlers(40), draft: 'same time tomorrow? I can host again, bring snacks' });

/** Over the limit, light. */
export const ComposerOverLimitLight = story({ mode: 'light', handlers: limitHandlers(40), draft: 'same time tomorrow? I can host again, bring snacks' });

/** Editing a message that is over the (lowered) limit: the count ends the edit hint, save is off. */
export const EditingOverLimit = story({ handlers: limitHandlers(18), steps: [openActions('bringing the headset'), press('Edit message')] });

/** A send that failed: the reason, Retry and Delete (Retry turns busy while it runs: `kit-message-row--states`). */
export const FailedSend = story({
  handlers: [http.get(messagesPath, () => HttpResponse.json({ messages: [...MESSAGES, FAILED].reverse(), continuationToken: undefined }))],
});

/** Light: your own message's actions. */
export const ActionsOwnMessageLight = story({ mode: 'light', steps: [openActions('bringing the headset')] });

/** Light: editing in place. */
export const EditingInPlaceLight = story({ mode: 'light', steps: [openActions('bringing the headset'), press('Edit message')] });

/** Light: a failed send. */
export const FailedSendLight = story({
  mode: 'light',
  handlers: [http.get(messagesPath, () => HttpResponse.json({ messages: [...MESSAGES, FAILED].reverse(), continuationToken: undefined }))],
});

/** Light: no permission to post. */
export const ComposerNoPermissionLight = story({ mode: 'light', handlers: capsHandlers({ post: false, attach: false }) });

// --- Rich rows (PR 10d-A) ---

const GIF_URL = 'https://media.giphy.com/media/story/giphy.gif';
const BANNER_URL = 'https://trailheads.example/banner.png';
const ICON_URL = 'https://trailheads.example/favicon.ico';
const BANNER_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 191 100"><rect width="191" height="100" fill="#5FD49A"/><path d="M0 100 L60 40 L100 80 L140 30 L191 100 Z" fill="#121214"/></svg>';
const GIF_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 27"><rect width="48" height="27" fill="#FFA366"/><circle cx="24" cy="13.5" r="7" fill="#121214"/></svg>';

const LINK_AND_GIF = [
  message('u-aiko', at(0, 22), [text('the route for saturday https://trailheads.example/routes/ridge-loop')], {
    linkPreviews: [
      {
        url: 'https://trailheads.example/routes/ridge-loop',
        title: 'The ridge loop, in late autumn',
        description: 'Eleven kilometres, one steep climb and the best view of the valley before the snow comes in.',
        siteName: 'Trailheads',
        imageUrl: BANNER_URL,
        faviconUrl: ICON_URL,
      },
    ],
  }),
  message('u-dropbear', at(0, 23), [text(GIF_URL)]),
];

const MEDIA = [
  message('u-gracie', at(0, 24), [text('clip and the voice note')], {
    attachments: [
      { id: 'f-clip', filename: 'last-night.mp4', fileType: 'VIDEO', mimeType: 'video/mp4', size: 12_400_000, width: 1920, height: 1080, hasThumbnail: true },
      { id: 'f-note', filename: 'voice-note.ogg', fileType: 'AUDIO', mimeType: 'audio/ogg', size: 420_000 },
    ],
  }),
  message('u-kwam3', at(0, 25), [text('two more screens')], {
    attachments: [
      { id: 'f-shot-2', filename: 'lobby.png', fileType: 'IMAGE', mimeType: 'image/png', size: 302_000, width: 1600, height: 900 },
      { id: 'f-shot-3', filename: 'scoreboard.png', fileType: 'IMAGE', mimeType: 'image/png', size: 220_000, width: 900, height: 1600 },
    ],
    reactions: [
      { emoji: '🔥', userIds: ['me', 'u-aiko', 'u-dropbear', 'u-gracie'] },
      { emoji: '👍', userIds: ['u-kwam3'] },
    ],
  }),
];

/** The new rows last (the list opens at its newest): media, then the link card and the GIF. */
const RICH = [...MESSAGES, ...MEDIA, ...LINK_AND_GIF];
/** The same rows with the media last. */
const RICH_MEDIA_LAST = [...MESSAGES, ...LINK_AND_GIF, ...MEDIA];

const richHandlers: HttpHandler[] = [
  http.get(messagesPath, () => HttpResponse.json({ messages: [...RICH].reverse(), continuationToken: undefined })),
  ...remoteHandlers(),
];

const richMediaHandlers: HttpHandler[] = [
  http.get(messagesPath, () => HttpResponse.json({ messages: [...RICH_MEDIA_LAST].reverse(), continuationToken: undefined })),
  ...remoteHandlers(),
];

function remoteHandlers(): HttpHandler[] {
  return [
  // Pictures from other sites, served here so the story needs no network.
  http.get(BANNER_URL, () => new HttpResponse(BANNER_SVG, { headers: { 'Content-Type': 'image/svg+xml' } })),
  http.get(ICON_URL, () => new HttpResponse(GIF_SVG, { headers: { 'Content-Type': 'image/svg+xml' } })),
  http.get(GIF_URL, () => new HttpResponse(GIF_SVG, { headers: { 'Content-Type': 'image/svg+xml' } })),
  http.get('/api/file/:id', () => new HttpResponse(PICTURE_SVG, { headers: { 'Content-Type': 'image/svg+xml' } })),
  ];
}

/** Anything on the page with this name (a row's control, not only a sheet's). */
const anyNamed = (name: string) => () =>
  [...document.querySelectorAll<HTMLElement>('button, [role="button"]')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name) ?? null;

/** A link preview card and a GIF link drawn as the GIF (no words, no card). */
export const RichRows = story({ handlers: richHandlers });

/** The same, light. */
export const RichRowsLight = story({ mode: 'light', handlers: richHandlers });

/** A webhook's message with an avatar from another site. */
const WEBHOOK_ROW = message('', at(0, 26), [text('Deployed v0.11.1 to staging.')], {
  authorId: null,
  webhook: { id: 'wh-story', name: 'Deploy bot', avatarUrl: 'https://bots.example/deploy.png' },
});

/** A webhook's post: the "APP" tag after its name. */
export const WebhookMessage = story({
  handlers: [http.get(messagesPath, () => HttpResponse.json({ messages: [...RICH, WEBHOOK_ROW].reverse(), continuationToken: undefined }))],
});

/** The reader turned "Load pictures and previews from other sites" off (the appearance settings say so). */
const remoteOffHandler = http.get('/api/appearance-settings', () =>
  HttpResponse.json({
    id: 'appearance-1',
    userId: 'me',
    themeMode: 'dark',
    accentColor: 'purple',
    intensity: 'minimal',
    baseColor: '#8e75ff',
    matchSystem: false,
    loadRemoteContent: false,
    createdAt: '2025-01-01T00:00:00Z',
    updatedAt: '2025-01-01T00:00:00Z',
  }),
);

const remoteOffHandlers: HttpHandler[] = [
  remoteOffHandler,
  http.get(messagesPath, () => HttpResponse.json({ messages: [...RICH, WEBHOOK_ROW].reverse(), continuationToken: undefined })),
  ...remoteHandlers(),
];

/**
 * "Load pictures and previews from other sites" off: the link card keeps its words with the generic link icon and
 * no picture box, the GIF link stays its words and card, and the webhook keeps its initial.
 */
export const RichRowsRemoteOff = story({ handlers: remoteOffHandlers });

/** The same, light. */
export const RichRowsRemoteOffLight = story({ mode: 'light', handlers: remoteOffHandlers });

/** A video with its still and an audio file (both with Play: nothing loads before it), two pictures, reactions. */
export const RichMedia = story({ handlers: richMediaHandlers });

/** The same, light. */
export const RichMediaLight = story({ mode: 'light', handlers: richMediaHandlers });

/** A picture pressed: the viewer, full screen, "1 of 2" with Download and Close. */
export const PictureViewer = story({ handlers: richMediaHandlers, steps: [{ find: anyNamed('Open image lobby.png'), run: (el) => el.click() }] });

/** The viewer, light. */
export const PictureViewerLight = story({
  mode: 'light',
  handlers: richMediaHandlers,
  steps: [{ find: anyNamed('Open image lobby.png'), run: (el) => el.click() }],
});

/** Who reacted, from the message's actions ("See reactions"): one group per reaction, its people by name. */
export const ReactionsSheet = story({ handlers: richMediaHandlers, steps: [openActions('two more screens'), press('See reactions')] });

/** Who reacted, light. */
export const ReactionsSheetLight = story({ mode: 'light', handlers: richMediaHandlers, steps: [openActions('two more screens'), press('See reactions')] });

/** A send refused while the reader is timed out: the row names the time-out, not the server's refusal. */
export const FailedSendTimedOut = story({
  handlers: [
    ...capsHandlers(timedOutCaps(new Date(Date.now() + 4 * 60_000).toISOString())),
    http.get(messagesPath, () =>
      HttpResponse.json({ messages: [...MESSAGES, { ...FAILED, sendError: 'You do not have permission' }].reverse(), continuationToken: undefined }),
    ),
  ],
});

/** The same, light. */
export const FailedSendTimedOutLight = story({
  mode: 'light',
  handlers: [
    ...capsHandlers(timedOutCaps(new Date(Date.now() + 4 * 60_000).toISOString())),
    http.get(messagesPath, () =>
      HttpResponse.json({ messages: [...MESSAGES, { ...FAILED, sendError: 'You do not have permission' }].reverse(), continuationToken: undefined }),
    ),
  ],
});

// --- Threads and pinned messages (PR 10d-B) ---

/** The message with "3 replies" (the code block), its id. */
const THREAD_PARENT = MESSAGES[5].id;
const threadReply = (authorId: string, minutes: number, words: string, extra: Record<string, unknown> = {}) =>
  message(authorId, at(0, minutes), [text(words)], { parentMessageId: THREAD_PARENT, ...extra });
const REPLIES = [
  threadReply('u-kwam3', 13, 'count me in, I will bring the snacks again'),
  threadReply('u-dropbear', 14, 'can we do 9:15? I have a thing until 9'),
  threadReply('me', 14, 'fine by me', { reactions: [{ emoji: '👍', userIds: ['u-aiko'] }] }),
];
const LONG_REPLIES = Array.from({ length: 40 }, (_, i) =>
  threadReply(['u-kwam3', 'u-dropbear', 'me', 'u-gracie'][i % 4], 13 + Math.floor(i / 4), `reply ${i + 1}: ${i % 5 === 0 ? 'a longer thought that wraps over a couple of lines on a phone, as replies do' : 'ok'}`),
);
const repliesHandler = (replies: unknown[], continuationToken?: string) =>
  http.get('/api/threads/:id/replies', () => HttpResponse.json({ replies, continuationToken }));
const metadataHandler = (isSubscribed: boolean) =>
  http.get('/api/threads/:id/metadata', ({ params }) =>
    HttpResponse.json({ replyCount: 3, parentMessageId: params.id, lastReplyAt: null, isSubscribed }),
  );
const threadHandlers = (replies: unknown[] = REPLIES, isSubscribed = true): HttpHandler[] => [repliesHandler(replies), metadataHandler(isSubscribed)];
const openRepliesButton = {
  find: () => document.querySelector<HTMLElement>('button[aria-label="3 replies, open the thread"]'),
  run: (el: HTMLElement) => el.click(),
};

/** A thread open over its channel: the parent, "3 replies", the replies, Follow on, the reply composer. */
export const ThreadOpen = story({ handlers: threadHandlers(), steps: [openRepliesButton] });

const catchUp = threadCatchUp('u-kwam3');

/** A thread that catches up after a reconnect (see `fixtures/threadCatchUp`): 30 replies loaded, followed. */
export const ThreadMissedReplies = story({
  handlers: [catchUp.handler, metadataHandler(true)],
  steps: [openRepliesButton],
  extra: <catchUp.Events />,
});

/** The same, light. */
export const ThreadOpenLight = story({ mode: 'light', handlers: threadHandlers(), steps: [openRepliesButton] });

/** A long thread (40 replies), opened at the top as the old phone thread; not followed. */
export const ThreadLong = story({ handlers: threadHandlers(LONG_REPLIES, false), steps: [openRepliesButton] });

/** Replies still loading. */
export const ThreadLoading = story({
  handlers: [
    http.get('/api/threads/:id/replies', async () => {
      await delay('infinite');
      return HttpResponse.json({ replies: [] });
    }),
    metadataHandler(false),
  ],
  steps: [openRepliesButton],
});

/** Replies failed to load: Try again. */
export const ThreadError = story({
  handlers: [http.get('/api/threads/:id/replies', () => HttpResponse.json({ statusCode: 500, message: 'nope' }, { status: 500 })), metadataHandler(false)],
  steps: [openRepliesButton],
});

/** "Reply in thread" on your own message: a thread with no replies yet. */
export const ThreadEmpty = story({
  handlers: threadHandlers([], false),
  steps: [openActions('bringing the headset'), press('Reply in thread')],
});

/** A thread on a message with a picture and a file: the parent's attachments at the top. */
export const ThreadParentWithAttachments = story({
  handlers: threadHandlers(REPLIES.slice(0, 1)),
  steps: [openActions('screens from last night'), press('Reply in thread')],
});

/** A cold link to a thread whose message was deleted: "This thread is gone" with Back. */
export const ThreadParentDeleted = story({
  search: '?thread=m-deleted',
  handlers: [
    http.get('/api/messages/m-deleted', () => HttpResponse.json({ statusCode: 404, message: 'Message not found' }, { status: 404 })),
    ...threadHandlers([]),
  ],
});

/** A half-typed reply in the thread's own draft. */
export const ThreadComposerDraft = story({
  handlers: threadHandlers(),
  draft: 'I can do 9:15 too',
  draftKey: `thread:${THREAD_PARENT}`,
  steps: [openRepliesButton],
});

/**
 * A thread reply held by its parent channel's slow mode: the reply stays in the thread box while the line shows
 * over it (the fake socket never acks, so the wait stays at the full gap).
 */
export const ThreadComposerSlowmode = story({
  handlers: [...threadHandlers(), ...slowmodeHandlers(60)],
  draft: 'I can do 9:15 too',
  draftKey: `thread:${THREAD_PARENT}`,
  steps: [openRepliesButton, sendThreadComposer],
});

/** The thread reply held by slow mode, at phone width. */
export const ThreadComposerSlowmodePhone = story({
  handlers: [...threadHandlers(), ...slowmodeHandlers(60)],
  draft: 'I can do 9:15 too',
  draftKey: `thread:${THREAD_PARENT}`,
  steps: [openRepliesButton, sendThreadComposer],
});
ThreadComposerSlowmodePhone.meta = { viewports: ['phone', 'phone-small'] };

/** The thread beside the channel in a 1280 px window, where the channel has the least room of the usual desktops. */
export const ThreadOpen1280 = story({ handlers: threadHandlers(), steps: [openRepliesButton] });
ThreadOpen1280.meta = { viewports: ['desktop-1280'] };

/** A reply of several lines in the thread's box. */
export const ThreadComposerLongDraft = story({
  handlers: threadHandlers(),
  draft: 'I can do 9:15 too, but only if someone else brings the headset this time, mine has been making that noise since last week',
  draftKey: `thread:${THREAD_PARENT}`,
  steps: [openRepliesButton],
});
ThreadComposerLongDraft.meta = { viewports: ['phone', 'tablet', 'desktop-1280', 'desktop'] };

/** Editing your own reply in place, inside the thread's narrow column. */
export const ThreadEditing = story({
  handlers: threadHandlers(),
  steps: [openRepliesButton, openActions('fine by me'), press('Edit message')],
});

/**
 * Members pressed (PR 10e): at wide the header's Members is a toggle and this hides the island (the button is then
 * unpressed); at tablet and phone widths it opens the members Sheet.
 */
export const MembersPressed = story({
  steps: [{ find: () => document.querySelector<HTMLElement>('main button[aria-label="Members"]'), run: (el: HTMLElement) => el.click() }],
});

/** No right to reply in threads: the notice in the composer's place. */
export const ThreadComposerNoPermission = story({
  handlers: [...threadHandlers(), ...capsHandlers({ threadReply: false, post: false, attach: false })],
  steps: [openRepliesButton],
});

const pinOf = (m: (typeof MESSAGES)[number], extra: Record<string, unknown> = {}) => ({
  ...m,
  pinned: true,
  pinnedAt: at(0, 30),
  pinnedBy: 'u-aiko',
  author: { id: m.authorId, ...PEOPLE[m.authorId as string], avatarUrl: null },
  ...extra,
});
const PINS = [pinOf(MESSAGES[5]), pinOf(MESSAGES[7]), pinOf(MESSAGES[0]), pinOf(REPLIES[1])];
/** The reader's community roles: a plain member (none), or a moderator who may unpin. */
const communityRoles = (actions: string[]): HttpHandler =>
  http.get(`/api/roles/my/community/${LOUNGE_COMMUNITY_ID}`, () =>
    HttpResponse.json({
      resourceType: 'COMMUNITY',
      userId: 'me',
      resourceId: LOUNGE_COMMUNITY_ID,
      roles: actions.length === 0 ? [] : [{ id: 'r-mod', name: 'Moderator', actions }],
    }),
  );
const member = communityRoles([]);
const moderator = communityRoles(['PIN_MESSAGE', 'UNPIN_MESSAGE', 'DELETE_MESSAGE']);
const pinsHandler = (pins: unknown[]) => http.get(`/api/moderation/pins/${CHANNEL}`, () => HttpResponse.json(pins));
const openPinned = [
  { find: () => document.querySelector<HTMLElement>('button[aria-label="More"]'), run: (el: HTMLElement) => el.click() },
  {
    find: () => [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((item) => item.textContent?.startsWith('Pinned messages')) ?? null,
    run: (el: HTMLElement) => el.click(),
  },
];

/** Pinned messages, as a member: who, when, the words or files; a pinned thread reply among them. */
export const PinnedList = story({ handlers: [pinsHandler(PINS), member], steps: openPinned });

/** The same, light. */
export const PinnedListLight = story({ mode: 'light', handlers: [pinsHandler(PINS), member], steps: openPinned });

/** As a moderator: Unpin on every pin. */
export const PinnedListModerator = story({ handlers: [pinsHandler(PINS), moderator, ...moderatorHandlers], steps: openPinned });

/** Thirty pins: the sheet scrolls. */
export const PinnedListMany = story({
  handlers: [pinsHandler(Array.from({ length: 30 }, (_, i) => pinOf(MESSAGES[i % MESSAGES.length], { id: `pin-${i}` }))), member],
  steps: openPinned,
});

/** Nothing pinned yet. */
export const PinnedListEmpty = story({ handlers: [pinsHandler([])], steps: openPinned });

/** Still loading. */
export const PinnedListLoading = story({
  handlers: [
    http.get(`/api/moderation/pins/${CHANNEL}`, async () => {
      await delay('infinite');
      return HttpResponse.json([]);
    }),
  ],
  steps: openPinned,
});

/** Failed to load: Try again. */
export const PinnedListError = story({
  handlers: [http.get(`/api/moderation/pins/${CHANNEL}`, () => HttpResponse.json({ statusCode: 500, message: 'nope' }, { status: 500 }))],
  steps: openPinned,
});

// --- Composer extras (PR 10d-C): the emoji and GIF pickers, More reactions, the drop look, the edit hint ---

/** Types `value` into the open sheet's search field (as typing does: React reads the input event). */
const searchFor = (value: string) => ({
  find: () => document.querySelector<HTMLInputElement>('[role="dialog"] input[type="search"]'),
  run: (el: HTMLElement) => {
    const input = el as HTMLInputElement;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  },
});
const pressAny = (name: string) => ({ find: anyNamed(name), run: (el: HTMLElement) => el.click() });
const openEmoji = pressAny('Add emoji');
const openGifs = pressAny('Send a GIF');

/** The community's custom emoji (their pictures are the sandbox's placeholder files). */
const customEmojiHandler = http.get(`/api/custom-emoji/community/${LOUNGE_COMMUNITY_ID}`, () =>
  HttpResponse.json(
    ['party_parrot', 'blobwave', 'catjam', 'this_is_fine', 'sus'].map((name, i) => ({
      id: `ce-${i}`,
      name,
      fileId: `emoji-${name}`,
      communityId: LOUNGE_COMMUNITY_ID,
      uploadedById: 'u-aiko',
      createdAt: '2026-01-01T00:00:00.000Z',
    })),
  ),
);
const gifSearchOn = http.get('/api/instance/settings/public', () =>
  HttpResponse.json({
    name: 'Semaphore',
    registrationMode: 'INVITE_ONLY',
    maxFileSizeBytes: 25 * 1024 * 1024,
    gifSearchEnabled: true,
    passwordResetEnabled: true,
    desktopBrowserLogin: true,
    appBrowserLogin: true,
    deviceLinkNotes: true,
    encryptedDms: false,
    passwordSignIn: true,
    oidc: null,
  }),
);

/** The composer with GIF search on: the GIF and emoji buttons in the field. */
export const ComposerPickerButtons = story({ handlers: [gifSearchOn, ...showcaseGifHandlers()] });

/** The emoji picker from the composer: recently used, the community's custom emoji, then the built-in set. */
export const EmojiPicker = story({ handlers: [customEmojiHandler], recent: ['🔥', '👍', 'custom:ce-0', '🎉'], steps: [openEmoji] });

/** The same, light. */
export const EmojiPickerLight = story({ mode: 'light', handlers: [customEmojiHandler], recent: ['🔥', '👍', 'custom:ce-0', '🎉'], steps: [openEmoji] });

/** A first-time reader: no recently used row, no custom emoji. */
export const EmojiPickerFirstTime = story({ steps: [openEmoji] });

/** Searching "cat": matching custom and built-in emoji, by section. */
export const EmojiPickerSearch = story({ handlers: [customEmojiHandler], steps: [openEmoji, searchFor('cat')] });

/** A search that matches nothing. */
export const EmojiPickerNoResults = story({ handlers: [customEmojiHandler], steps: [openEmoji, searchFor('qqqq')] });

/** More reactions, from a message's actions: the same picker, reacting to the message. */
export const ReactionPicker = story({ handlers: [customEmojiHandler], steps: [openActions('you in?'), press('More reactions')] });

/** The GIF picker: the provider's featured GIFs. */
export const GifPicker = story({ handlers: [gifSearchOn, ...showcaseGifHandlers()], steps: [openGifs] });

/** The same, light. */
export const GifPickerLight = story({ mode: 'light', handlers: [gifSearchOn, ...showcaseGifHandlers()], steps: [openGifs] });

/** Still loading. */
export const GifPickerLoading = story({
  handlers: [
    gifSearchOn,
    http.get('/api/gifs/featured', async () => {
      await delay('infinite');
      return HttpResponse.json({ results: [] });
    }),
  ],
  steps: [openGifs],
});

/** GIF search fails (no provider key on the server answers 503): why, with Try again. */
export const GifPickerError = story({
  handlers: [gifSearchOn, http.get('/api/gifs/featured', () => HttpResponse.json({ statusCode: 503, message: 'GIF search is not configured' }, { status: 503 }))],
  steps: [openGifs],
});

/** A search with no results. */
export const GifPickerNoResults = story({
  handlers: [gifSearchOn, http.get('/api/gifs/featured', () => HttpResponse.json({ results: [] }))],
  steps: [openGifs],
});

/** Files dragged over the conversation: the composer shows where they go. */
export const ComposerDropActive = story({
  steps: [
    {
      find: () => document.querySelector<HTMLElement>('[data-chat-pane-drop]'),
      run: (el: HTMLElement) => {
        const data = new DataTransfer();
        data.items.add(new File(['x'], 'notes.txt', { type: 'text/plain' }));
        el.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: data }));
      },
    },
  ],
});

/** The mention list in a private channel offers only the people in it (alexk and aiko here). */
export const ComposerMentionListPrivate = story({ handlers: privateHandlers, draft: 'hey @', steps: [caretToEnd] });

/** Your own pinned message's actions: Unpin with its own icon. */
export const ActionsUnpin = story({
  handlers: [
    ...moderatorHandlers,
    http.get(messagesPath, () =>
      HttpResponse.json({ messages: [...MESSAGES].reverse().map((m) => (m.spans[0] as { text?: string }).text?.includes('bringing the headset') ? { ...m, pinned: true } : m), continuationToken: undefined }),
    ),
  ],
  steps: [openActions('bringing the headset')],
});

// --- Desktop input (PR 10e) ---

/** The row's toolbar on hover or focus: Add reaction, Reply, Reply in thread, More actions (desktop width only). */
export const WideRowHover = story({ steps: [focusRow('you in?')] });

/** Light: the row's toolbar. */
export const WideRowHoverLight = story({ mode: 'light', steps: [focusRow('you in?')] });

/** A right-click on your own message: the actions Menu at the pointer (desktop); the Sheet at phone and tablet. */
export const WideContextMenuOwn = story({ steps: [rightClick('bringing the headset')] });

/** Light: the Menu on your own message. */
export const WideContextMenuOwnLight = story({ mode: 'light', steps: [rightClick('bringing the headset')] });

/** A right-click on someone else's message, as a plain member: Reply, Reply in thread, Add reaction, Copy. */
export const WideContextMenuOther = story({ steps: [rightClick('you in?')] });

/** As a moderator: Pin and Delete too, after a divider. */
export const WideContextMenuModerator = story({ handlers: moderatorHandlers, steps: [rightClick('you in?')] });

/** Who reacted, as the reaction's tooltip (desktop width; keyboard focus here, a hover in use). */
export const WideReactionTooltip = story({ steps: [focusReaction('supercalifragilistic')] });

/** Light: who reacted. */
export const WideReactionTooltipLight = story({ mode: 'light', steps: [focusReaction('supercalifragilistic')] });

/** The channel has a level of its own (All messages); the reader's default is only @mentions. */
const notificationHandlers: HttpHandler[] = [
  http.get(`/api/notifications/channels/${CHANNEL}/override`, () => HttpResponse.json({ id: 'o-1', userId: 'me', channelId: CHANNEL, level: 'all', createdAt: at(2, 0), updatedAt: at(2, 0) })),
  http.get('/api/notifications/settings', () => HttpResponse.json({ id: 's-1', userId: 'me', defaultChannelLevel: 'mentions' })),
];

/** The header's More: Notifications says the channel's level. */
export const WideNotificationsInMore = story({ handlers: notificationHandlers, steps: [headerMore] });

/** The levels, the channel's own (All messages) checked. */
export const WideNotificationLevels = story({ handlers: notificationHandlers, steps: [headerMore, press('Notifications: All messages')] });

/** Light: the levels. */
export const WideNotificationLevelsLight = story({
  mode: 'light',
  handlers: notificationHandlers,
  steps: [headerMore, press('Notifications: All messages')],
});

/** Phone: the header's More has the channel's notification level too (the menu is at every width). */
export const PhoneNotificationsInMore = story({ handlers: notificationHandlers, steps: [headerMore] });

// --- Search (PR 10e, B9): the right island at desktop width, the right Sheet at tablet width (a phone keeps the old
// search screen, so these are tablet and desktop only). ---

const SEARCH_HITS = [
  message('u-kwam3', at(1, 2), [text('ok that run was cursed, same time tomorrow?')]),
  message('u-aiko', at(0, 18), [text('the run tomorrow is at 9, bring snacks for the long boss fight in the second half')]),
  message('u-gracie', at(3, 40), [text('a run with a name that is far too long for anything')]),
];
const COMMUNITY_HITS = [
  { ...message('u-dropbear', at(0, 5), [text('clip of the run: the boss went down in one go')], { channelId: 'ch-clips' }), channelName: 'clips' },
  { ...SEARCH_HITS[0], channelName: 'general' },
  { ...message('u-kwam3', at(2, 30), [text('lfg for a run tonight, 2 spots')], { channelId: 'ch-lfg' }), channelName: 'lfg' },
];
const searchHandlers = (channel: unknown[] | 'error' | 'slow', community: unknown[] = COMMUNITY_HITS): HttpHandler[] => [
  http.get(`/api/messages/search/channel/${CHANNEL}`, async () => {
    if (channel === 'slow') await delay('infinite');
    if (channel === 'error') return HttpResponse.json({ statusCode: 500, message: 'nope' }, { status: 500 });
    return HttpResponse.json(channel);
  }),
  http.get(`/api/messages/search/community/${LOUNGE_COMMUNITY_ID}`, () => HttpResponse.json(community)),
];
const openSearch = [headerMore, press('Search messages')];
/** Types into the search field (as a user would: the input event React listens to). */
const typeSearch = (query: string) => ({
  find: () => document.querySelector<HTMLInputElement>('input[type="search"]'),
  run: (el: HTMLElement) => {
    const field = el as HTMLInputElement;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field, query);
    field.dispatchEvent(new Event('input', { bubbles: true }));
  },
});
const allChannels = {
  find: () => [...document.querySelectorAll<HTMLElement>('[role="tab"]')].find((tab) => tab.textContent === 'All channels') ?? null,
  run: (el: HTMLElement) => el.click(),
};

/** Just opened: the field has focus, a line says what it searches. */
export const SearchOpen = story({ handlers: searchHandlers(SEARCH_HITS), steps: openSearch });

/** Results in this channel: who, when, the words (long ones cut). */
export const SearchResults = story({ handlers: searchHandlers(SEARCH_HITS), steps: [...openSearch, typeSearch('run')] });

/** Light: the results. */
export const SearchResultsLight = story({ mode: 'light', handlers: searchHandlers(SEARCH_HITS), steps: [...openSearch, typeSearch('run')] });

/** All channels: each result names its channel. */
export const SearchAllChannels = story({ handlers: searchHandlers(SEARCH_HITS), steps: [...openSearch, typeSearch('run'), allChannels] });

/** Twenty results (the most a search returns): only the list scrolls; the heading and the field stay. */
export const SearchManyResults = story({
  handlers: searchHandlers(Array.from({ length: 20 }, (_, i) => ({ ...SEARCH_HITS[i % SEARCH_HITS.length], id: `hit-${i}` }))),
  steps: [...openSearch, typeSearch('run')],
});

/** Nothing in this channel: "Search all channels". */
export const SearchNoResults = story({ handlers: searchHandlers([]), steps: [...openSearch, typeSearch('zebracorn')] });

/** The search failed: Try again. */
export const SearchError = story({ handlers: searchHandlers('error'), steps: [...openSearch, typeSearch('run')] });

/** Still searching. */
export const SearchLoading = story({ handlers: searchHandlers('slow'), steps: [...openSearch, typeSearch('run')] });

// A phone's Search is the old search screen: these are tablet and desktop stories.
for (const searchStory of [SearchOpen, SearchResults, SearchResultsLight, SearchAllChannels, SearchManyResults, SearchNoResults, SearchError, SearchLoading]) {
  searchStory.meta = { viewports: ['tablet', 'desktop'] };
}
