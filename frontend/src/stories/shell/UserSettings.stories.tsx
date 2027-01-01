/**
 * The user settings (`/settings`, `/settings/:section`; shell/lounge/screens/UserSettingsScreen.tsx) in
 * the real Lounge frame (#848 C4, U1a): Notifications, Appearance, Privacy and Sessions on the `settings` template,
 * each with its loading, error and edge states, in and out of a call.
 */
import { useRef, useState, type JSX, type ReactNode } from 'react';
import { delay, http, HttpResponse, type HttpHandler } from 'msw';
import { IncomingCallProvider } from '../../contexts/IncomingCallContext';
import { LOUNGE_ROUTES, USER_SETTINGS_PATH, USER_SETTINGS_SECTION_PATH } from '../../shell/loungeRoutes';
import { LoungeFrame } from '../../shell/lounge/frame/LoungeFrame';
import type { ModeName } from '../../theme/derive/derivePalette';
import { defineComponent } from '../fixtures/componentStory';
import { ThemedStage } from '../fixtures/ThemedStage';
import { looksHandler, type Looks } from '../fixtures/looks';
import { KitFrameStage } from '../fixtures/kitStory';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { LOUNGE_COMMUNITY_ID, loungeCommunityHandlers } from '../fixtures/loungeCommunityHandlers';
import { RoomContext } from '../../contexts/RoomContextDef';
import { SpeakingProvider } from '../../contexts/SpeakingContext';
import { channelVoiceState, createMediaRoom } from '../fixtures/edge/voice';
import { useDriver, wait } from '../fixtures/edge/chat';
import { avatarFileId, bannerFileId } from '../fixtures/avatars';
import { onDevice, onHomeScreen, withWebInstall } from '../fixtures/device';
import { oidcSettings } from '../fixtures/oidcSettings';
import { E2eeSourceContext } from '../../data/e2eeDevices';
import { SignOutQuestionHost } from '../../shell/lounge/pieces/signOutConfirm';
import { useSignOutRequest } from '../../shell/lounge/pieces/signOutRequest';
import { createFakeE2ee, e2eeDevice, e2eeRecovery, e2eeSnapshot, e2eeWaiting, THIS_DEVICE, type FakeAnswers } from '../fixtures/e2ee';
import type { E2eeSnapshot } from '../../e2ee/device';

const listRoute = LOUNGE_ROUTES.find((route) => route.path === USER_SETTINGS_PATH)!;
const sectionRoute = LOUNGE_ROUTES.find((route) => route.path === USER_SETTINGS_SECTION_PATH)!;

const minutesAgo = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const session = (id: string, deviceName: string, minutes: number, isCurrent = false, ipAddress: string | null = null) => ({
  id,
  deviceName,
  ipAddress,
  lastUsedAt: minutesAgo(minutes),
  createdAt: '2026-01-01T00:00:00.000Z',
  isCurrent,
});

const SESSIONS = [
  session('s-this', 'Firefox on Linux', 0, true, '203.0.113.7'),
  session('s-phone', 'Semaphore on Android', 42, false, '198.51.100.23'),
  session('s-work', 'Chrome on Windows', 60 * 26),
  session('s-desktop', 'Semaphore Desktop on Windows', 60 * 24 * 9, false, '192.0.2.200'),
];

const notificationRow = (overrides: Record<string, unknown> = {}) => ({
  id: 'notif-settings-1',
  userId: bigCommunityScenario.me.id,
  desktopEnabled: true,
  playSound: true,
  soundType: 'mention',
  doNotDisturb: true,
  dndStartTime: '23:00',
  dndEndTime: '07:30',
  dndTimezone: 'Europe/Berlin',
  defaultChannelLevel: 'mentions',
  dmNotifications: true,
  friendRequestNotifications: true,
  createdAt: '2025-01-01T00:00:00Z',
  updatedAt: '2025-01-01T00:00:00Z',
  ...overrides,
});

const baseHandlers: HttpHandler[] = [
  http.get('/api/auth/sessions', () => HttpResponse.json(SESSIONS)),
  http.get('/api/notifications/settings', () => HttpResponse.json(notificationRow())),
];

const pending = (path: string) => http.get(path, async () => {
  await delay('infinite');
  return HttpResponse.json({});
});
const failing = (path: string) => http.get(path, () => HttpResponse.json({ message: 'Server error' }, { status: 500 }));

const me = bigCommunityScenario.me;
const [sharer] = bigCommunityScenario.users.filter((u) => u.id !== me.id);
const inCallRoom = createMediaRoom({ user: me }, [{ user: sharer, speaking: true }], {});
const inCallState = channelVoiceState(
  { id: 'vc-squad', name: 'Squad Up', communityId: LOUNGE_COMMUNITY_ID },
  { watchingScreenShares: new Set(), watchingCameras: new Set() },
);

/**
 * Clicks the first matching element once it shows (`useDriver`, so the capture waits for it): a story of a state that
 * only an interaction reaches. The text is the element's own, or its label's (a switch is named by `aria-labelledby`).
 */
function ClickOnShow({ selector, text }: { selector: string; text?: string }): null {
  useDriver([
    () => {
      const name = (candidate: HTMLElement) => {
        const labelledBy = candidate.getAttribute('aria-labelledby');
        return labelledBy ? document.getElementById(labelledBy)?.textContent : candidate.textContent;
      };
      const element = Array.from(document.querySelectorAll<HTMLElement>(selector)).find(
        (candidate) => text === undefined || name(candidate) === text,
      );
      if (!element) return false;
      element.click();
      return true;
    },
    wait(400),
  ]);
  return null;
}

interface StoryOptions {
  mode?: ModeName;
  handlers?: HttpHandler[];
  inCall?: boolean;
  /** Something to click once it shows (the unsaved-changes bar, a question): a selector, and the text it must have. */
  click?: { selector: string; text?: string };
  /** Drives the story further than one click. */
  extra?: ReactNode;
  /** The page's address, for what reads it. */
  path?: string;
  /** The themes and custom looks to draw and serve (`fixtures/ThemedStage`). */
  looks?: Looks;
  /** Saves changes, so a failing save shows. */
  sync?: boolean;
  /** This browser's encryption device; left out, the server has encrypted chats off. */
  e2ee?: FakeE2eeStory;
}

interface FakeE2eeStory extends FakeAnswers {
  snapshot: E2eeSnapshot;
  /** Devices whose question was closed before: it does not open by itself. */
  closed?: string[];
  /** Devices said no to that could not be signed out yet; the question is open for the first. */
  declined?: string[];
}

function WithE2ee({ e2ee, children }: { e2ee: FakeE2eeStory; children: ReactNode }): JSX.Element {
  const [source] = useState(() => {
    const fake = createFakeE2ee(e2ee.snapshot, e2ee);
    const waiting = (id: string) => e2ee.snapshot.waiting.find((entry) => entry.id === id) ?? { id, sessionId: null };
    for (const id of e2ee.closed ?? []) fake.memory.close(waiting(id));
    for (const id of e2ee.declined ?? []) fake.memory.decline(waiting(id));
    return fake;
  });
  return <E2eeSourceContext.Provider value={source}>{children}</E2eeSourceContext.Provider>;
}

const settingsStory = (section: string | null, { mode = 'dark', handlers = [], inCall = false, click, extra, path, looks, sync, e2ee }: StoryOptions = {}) =>
  defineComponent(
    bigCommunityScenario,
    () => {
      const choice = section === null
        ? ({ route: listRoute, params: {} } as const)
        : ({ route: sectionRoute, params: { section } } as const);
      const frame = (
        <Frame mode={mode} choice={choice} looks={looks} sync={sync}>
          {click && <ClickOnShow {...click} />}
          {extra}
        </Frame>
      );
      if (e2ee) return <WithE2ee e2ee={e2ee}>{frame}</WithE2ee>;
      return inCall ? (
        <RoomContext.Provider value={{ room: inCallRoom, setRoom: () => {}, getRoom: () => inCallRoom }}>
          <SpeakingProvider>{frame}</SpeakingProvider>
        </RoomContext.Provider>
      ) : (
        frame
      );
    },
    {
      maxWidth: false,
      path,
      extraHandlers: [...handlers, ...(looks ? [looksHandler(looks)] : []), ...baseHandlers, ...loungeCommunityHandlers],
      ...(inCall ? { voiceState: inCallState } : {}),
    },
  );

function Frame({
  mode,
  choice,
  children,
  looks,
  sync,
}: {
  looks?: Looks;
  sync?: boolean;
  mode: ModeName;
  choice: Parameters<typeof LoungeFrame>[0]['choice'];
  children?: ReactNode;
}): JSX.Element {
  const root = useRef<HTMLDivElement>(null);
  const screen = (
    <IncomingCallProvider>
      <div ref={root} style={{ display: 'contents' }}>
        <LoungeFrame choice={choice} rootRef={root} />
      </div>
      {children}
    </IncomingCallProvider>
  );
  return looks ? (
    <ThemedStage looks={looks} sync={sync}>
      {screen}
    </ThemedStage>
  ) : (
    <KitFrameStage mode={mode}>{screen}</KitFrameStage>
  );
}

/** Your profile with an avatar and a banner, so Remove shows for both. */
const withPictures = http.get('/api/users/profile', () =>
  HttpResponse.json({
    ...bigCommunityScenario.me,
    avatarUrl: avatarFileId(bigCommunityScenario.me.id, bigCommunityScenario.me.displayName ?? bigCommunityScenario.me.username),
    bannerUrl: bannerFileId(bigCommunityScenario.me.id),
    bio: 'Bass, synths and too many cables.\nAsk me about modular.',
  }),
);

/** Settings > Profile (#848 C4, U2): the live preview, the picture pickers and the fields. */
export const Profile = settingsStory('profile', { handlers: [withPictures] });

/** Profile, light. */
export const ProfileLight = settingsStory('profile', { mode: 'light', handlers: [withPictures] });

/** A removed banner: the preview shows the person's colour, and the unsaved-changes bar holds Reset and Save. */
export const ProfileUnsaved = settingsStory('profile', { handlers: [withPictures], click: { selector: 'button', text: 'Remove banner' } });

/** No avatar, banner, status or bio yet: initials, the colour banner, empty fields and no Remove buttons. */
export const ProfileEmpty = settingsStory('profile', {
  handlers: [
    http.get('/api/users/profile', () =>
      HttpResponse.json({ ...bigCommunityScenario.me, avatarUrl: null, bannerUrl: null, bio: null, status: null, displayName: null }),
    ),
  ],
});

/** The longest a name, status and bio can be: the preview wraps them. */
export const ProfileLongText = settingsStory('profile', {
  handlers: [
    http.get('/api/users/profile', () =>
      HttpResponse.json({
        ...bigCommunityScenario.me,
        displayName: 'Maximilian Featherstonehaugh',
        status: 'Touring through the spring: Berlin, Prague, Vienna, Budapest, Kraków, Warsaw, Vilnius, Riga, Tallinn and Helsinki. Hi!',
        bio: Array.from({ length: 10 }, (_, i) => `Paragraph ${i + 1}: a line about music, gear and the road, long enough to wrap.`)
          .join('\n')
          .slice(0, 500),
      }),
    ),
  ],
});

/** Profile while your profile loads. */
export const ProfileLoading = settingsStory('profile', { handlers: [pending('/api/users/profile')] });

/** Profile when your profile can't be loaded. */
export const ProfileError = settingsStory('profile', { handlers: [failing('/api/users/profile')] });

/** The list path: a phone shows the sections (Back first); wider, Profile beside it. */
export const List = settingsStory(null);

/** The list, light. */
export const ListLight = settingsStory(null, { mode: 'light' });

/** Notifications: Do Not Disturb on with its times, a sound picked, mentions by default. */
export const Notifications = settingsStory('notifications');

/** Notifications, light. */
export const NotificationsLight = settingsStory('notifications', { mode: 'light' });

/** Notifications with one change: the unsaved-changes bar pinned to the island's foot (Reset, Save changes). */
export const NotificationsUnsaved = settingsStory('notifications', { click: { selector: '[role="switch"]', text: 'Direct messages' } });

/** Notifications, everything off: no sound picker, no Do Not Disturb times. */
export const NotificationsAllOff = settingsStory('notifications', {
  handlers: [
    http.get('/api/notifications/settings', () =>
      HttpResponse.json(notificationRow({ desktopEnabled: false, playSound: false, doNotDisturb: false, dmNotifications: false, defaultChannelLevel: 'none' })),
    ),
  ],
});

/** Notifications with friend request alerts turned off. */
export const NotificationsFriendRequestsOff = settingsStory('notifications', {
  handlers: [
    http.get('/api/notifications/settings', () => HttpResponse.json(notificationRow({ friendRequestNotifications: false }))),
  ],
});

/** Notifications while they load. */
export const NotificationsLoading = settingsStory('notifications', { handlers: [pending('/api/notifications/settings')] });

/** Notifications that failed to load. */
export const NotificationsError = settingsStory('notifications', { handlers: [failing('/api/notifications/settings')] });

/** Voice & video as the nav row opens it: the devices the browser lists, and nothing opened until asked. */
export const Voice = settingsStory('voice');

/** Appearance: mode, match system, the colour (swatches and hex) and the intensity. */
export const Appearance = settingsStory('appearance');

/** Picks a theme once the settings have arrived, then shows the message at the top. */
function FailedSave(): null {
  useDriver([
    wait(800),
    () => {
      const tile = document.querySelector<HTMLInputElement>('input[type="radio"][value="ember"]');
      tile?.click();
      return !!tile;
    },
    wait(1200),
    () => {
      document.querySelector('[role="alert"]')?.scrollIntoView({ block: 'center' });
      return !!document.querySelector('[role="alert"]');
    },
  ]);
  return null;
}

/** Scrolls the element with this text to the middle, once it shows. */
function ScrollTo({ text }: { text: string }): null {
  useDriver([
    () => {
      const found = [...document.querySelectorAll('h3, p, span, button')].find((node) => node.textContent === text);
      found?.scrollIntoView({ block: 'center' });
      return !!found;
    },
    wait(200),
  ]);
  return null;
}

/** A named dark theme with a colored frame: the pick, "Start from this theme" and what the copy leaves out. */
export const AppearanceTheme = settingsStory('appearance', { looks: { darkTheme: 'arcade', lightTheme: 'fresh-paint' } });

/** The same, scrolled to the button under the grid. */
export const AppearanceStartFrom = settingsStory('appearance', {
  looks: { darkTheme: 'arcade' },
  extra: <ScrollTo text="Start from this theme" />,
});

/** A light theme, with the light grid on top. */
export const AppearanceLight = settingsStory('appearance', { looks: { mode: 'light', lightTheme: 'lemonade' } });

/** A high contrast theme: outlined islands. */
export const AppearanceHighContrast = settingsStory('appearance', { looks: { darkTheme: 'chalkboard' } });

/** Custom: background, accent, strength, shade and Reset, under the grid. */
export const AppearanceCustom = settingsStory('appearance', {
  looks: { customDark: { base: '#0f766e', accent: '#f09a62', tint: 3.6, shade: 'rich' } },
  extra: <ScrollTo text="Reset" />,
});

/** An accent too dark for its background: the line says it was made lighter. */
export const AppearanceAccentMoved = settingsStory('appearance', {
  looks: { customDark: { base: '#1d4ed8', accent: '#0b1030', tint: 2.5, shade: 'normal' } },
  extra: <ScrollTo text="Made lighter so it stands out." />,
});

/** Match system: both grids show a pick, each captioned. */
export const AppearanceMatchSystem = settingsStory('appearance', {
  looks: { matchSystem: true, darkTheme: 'ember', lightTheme: 'peach' },
});

/** The themes while the settings load. */
export const AppearanceLoading = settingsStory('appearance', { handlers: [pending('/api/appearance-settings')] });

/** The settings can't be loaded. */
export const AppearanceLoadFailed = settingsStory('appearance', { handlers: [failing('/api/appearance-settings')] });

/** A save that failed: the change shows here, with Try again. */
export const AppearanceSaveFailed = settingsStory('appearance', {
  looks: { darkTheme: 'blue-hour' },
  sync: true,
  handlers: [http.patch('/api/appearance-settings', () => new HttpResponse(null, { status: 500 }))],
  extra: <FailedSave />,
});

/** A server without themes: the one color and intensity, as before. */
export const AppearanceOlderServer = settingsStory('appearance', {
  handlers: [
    http.get('/api/appearance-settings', () =>
      HttpResponse.json({ themeMode: 'dark', accentColor: 'blue', intensity: 'balanced', baseColor: '#3b82f6', matchSystem: false, loadRemoteContent: true }),
    ),
  ],
});

/** An appearance answer that knows "Keep my voice out of replays". */
const replaySetting = (keepVoiceOutOfReplays: boolean) =>
  http.get('/api/appearance-settings', () =>
    HttpResponse.json({
      themeMode: 'dark', accentColor: 'blue', intensity: 'balanced', baseColor: '#3b82f6', matchSystem: false,
      loadRemoteContent: true, keepVoiceOutOfReplays,
    }),
  );
const REPLAY_SWITCH = { selector: '[role="switch"]', text: 'Keep my voice out of replays' };

/** Privacy: pictures from other sites on, your voice not kept out of replays. */
export const Privacy = settingsStory('privacy', { handlers: [replaySetting(false)] });
export const PrivacyReplayOn = settingsStory('privacy', { handlers: [replaySetting(true)] });
export const PrivacyReplaySaveFailed = settingsStory('privacy', {
  handlers: [replaySetting(false), http.patch('/api/appearance-settings', () => new HttpResponse(null, { status: 500 }))],
  click: REPLAY_SWITCH,
});
/** A server too old for the replay setting: the switch is off and says why. */
export const PrivacyReplayUnavailable = settingsStory('privacy', {
  handlers: [
    http.get('/api/appearance-settings', () =>
      HttpResponse.json({ themeMode: 'dark', accentColor: 'blue', intensity: 'balanced', baseColor: '#3b82f6', matchSystem: false, loadRemoteContent: true }),
    ),
  ],
});

/** Settings > Clips: your replay clips. */
export const Clips = settingsStory('clips', {
  handlers: [
    http.get('/api/livekit/clips', () =>
      HttpResponse.json(
        [1, 2, 3].map((i) => ({
          id: `clip-${i}`,
          fileId: `file-${i}`,
          channelId: null,
          durationSeconds: 45 * i,
          isPublic: i === 1,
          capturedAt: '2026-03-05T15:30:00Z',
          downloadUrl: `/file/file-${i}`,
          sizeBytes: 18_000_000 * i,
          filename: `replay-${i}.mp4`,
        })),
      ),
    ),
  ],
});
export const ClipsEmpty = settingsStory('clips', { handlers: [http.get('/api/livekit/clips', () => HttpResponse.json([]))] });

export const Sessions = settingsStory('sessions');

/** Sessions, light. */
export const SessionsLight = settingsStory('sessions', { mode: 'light' });

/** Sessions signed in only here: no other devices, no sign-out-everywhere button. */
export const SessionsOnlyThisDevice = settingsStory('sessions', {
  handlers: [http.get('/api/auth/sessions', () => HttpResponse.json([SESSIONS[0]]))],
});

/** Sessions with long device names: they wrap (read in full on a phone), and the sign-out buttons stay in the row. */
export const SessionsLongNames = settingsStory('sessions', {
  handlers: [
    http.get('/api/auth/sessions', () =>
      HttpResponse.json([
        session('s-this', 'Mozilla Firefox 147.0 (Nightly) on Arch Linux x86_64 with Wayland and a very long user agent', 0, true, '2001:db8:85a3:0000:0000:8a2e:0370:7334'),
        session('s-other', 'Semaphore Desktop 0.12.0 on Microsoft Windows 11 Pro for Workstations, build 26100.2314', 90, false, '2001:db8::ff00:42:8329'),
      ]),
    ),
  ],
});

/** Sessions while they load. */
export const SessionsLoading = settingsStory('sessions', { handlers: [pending('/api/auth/sessions')] });

/** Sessions that failed to load, with Try again. */
export const SessionsError = settingsStory('sessions', { handlers: [failing('/api/auth/sessions')] });

/** Sessions on a server that refuses the password for a sign-in code (`browser-tests/show-code.spec.ts`). */
export const SessionsShowCodeRefused = settingsStory('sessions', {
  handlers: [
    http.get('/api/auth/methods', () => HttpResponse.json({ hasPassword: true, passwordSignIn: true, provider: null })),
    http.post('/api/auth/device-link', () => HttpResponse.json({ statusCode: 403 }, { status: 403 })),
  ],
});

/** Sign out of all other devices: the question. */
export const SessionsConfirm = settingsStory('sessions', { click: { selector: 'button', text: 'Sign out of all other devices' } });

// ── Encrypted chats: which devices can read them, and "Is this you?" ─────────

const PHONE = 'd-phone';
const WORK = 'd-work';
const asking = (ask: 'ask' | 'doubt' | 'full' = 'ask') => e2eeSnapshot({ waiting: [e2eeWaiting(PHONE, 's-phone', { ask })] });

/** Presses the button with this text once a press counts (a new question takes none for half a second). */
function PressLater({ text }: { text: string }): null {
  useDriver([
    wait(1200),
    () => {
      const button = [...document.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')].find((node) => node.textContent === text);
      button?.click();
      return !!button;
    },
    wait(600),
  ]);
  return null;
}

/** Signed in just now, so the question says so. */
const freshPhone = (deviceName = 'Semaphore on Android', minutes = 0) =>
  http.get('/api/auth/sessions', () =>
    HttpResponse.json(
      SESSIONS.map((item) =>
        item.id === 's-phone' ? { ...item, deviceName, createdAt: minutesAgo(minutes) } : item,
      ),
    ),
  );

/** The question, over whatever screen is open. */
export const DeviceQuestion = settingsStory('sessions', { handlers: [freshPhone()], e2ee: { snapshot: asking() } });
export const DeviceQuestionLight = settingsStory('sessions', { mode: 'light', handlers: [freshPhone()], e2ee: { snapshot: asking() } });
export const DeviceQuestionLongName = settingsStory('sessions', {
  handlers: [freshPhone('Mozilla Firefox 147.0 (Nightly) on Arch Linux x86_64 with Wayland and a very long user agent', 42)],
  e2ee: { snapshot: asking() },
});
/** Two devices wait: one question, then the next. */
export const DeviceQuestionTwo = settingsStory('sessions', {
  handlers: [freshPhone()],
  e2ee: { snapshot: e2eeSnapshot({ waiting: [e2eeWaiting(PHONE, 's-phone'), e2eeWaiting(WORK, 's-work')] }) },
});
export const DeviceQuestionDoubt = settingsStory('sessions', { handlers: [freshPhone()], e2ee: { snapshot: asking('doubt') } });
const TEN_DEVICES = Array.from({ length: 10 }, (_, n) => e2eeDevice(n === 0 ? THIS_DEVICE : `d-${n}`, null, n === 0));
export const DeviceQuestionFull = settingsStory('sessions', {
  handlers: [freshPhone()],
  e2ee: { snapshot: { ...asking('full'), devices: TEN_DEVICES } },
});
/** Yes pressed, the answer still out. */
export const DeviceQuestionPressed = settingsStory('sessions', {
  handlers: [freshPhone()],
  e2ee: { snapshot: asking(), answer: 'never' },
  extra: <PressLater text="Yes, that's me" />,
});
export const DeviceQuestionFailed = settingsStory('sessions', {
  handlers: [freshPhone()],
  e2ee: { snapshot: asking(), answer: null },
  extra: <PressLater text="Yes, that's me" />,
});
/** After No, offline: the sign-out has still to be sent. */
export const DeviceQuestionOffline = settingsStory('sessions', {
  handlers: [freshPhone()],
  e2ee: { snapshot: asking(), declined: [PHONE] },
});
/** After No, for a device that stays on the list until this browser can remove it. */
export const DeviceQuestionDeniedListed = settingsStory('sessions', {
  handlers: [freshPhone()],
  e2ee: { snapshot: asking(), answer: { type: 'session_only' } },
  extra: <PressLater text="No, sign it out" />,
});
/** After No: the phone's session ends. */
let phoneSignedOut = false;
export const DeviceQuestionDenied = settingsStory('sessions', {
  handlers: [
    http.get('/api/auth/sessions', () =>
      HttpResponse.json(SESSIONS.filter((item) => !(phoneSignedOut && item.id === 's-phone'))),
    ),
  ],
  e2ee: {
    snapshot: asking(),
    answer: { type: 'unlisted' },
    onNo: (_device, set) => {
      phoneSignedOut = true;
      set({ waiting: [] });
    },
  },
  extra: <PressLater text="No, sign it out" />,
});

/** Sessions with one device that waits (its question closed) and others that can read. */
export const SessionsEncrypted = settingsStory('sessions', {
  e2ee: {
    snapshot: e2eeSnapshot({
      devices: [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d-desktop', 's-desktop')],
      waiting: [e2eeWaiting(PHONE, 's-phone')],
    }),
    closed: [PHONE],
  },
});
const thisBrowser = (more: Partial<E2eeSnapshot>) =>
  settingsStory('sessions', { e2ee: { snapshot: e2eeSnapshot({ devices: [], ...more }) } });
export const SessionsThisWaiting = thisBrowser({ phase: 'waiting' });
export const SessionsStartedOver = thisBrowser({ phase: 'stopped', why: 'started_over' });
export const SessionsRemoved = thisBrowser({ phase: 'stopped', why: 'removed' });
export const SessionsOldBrowser = thisBrowser({ phase: 'stopped', why: 'no_web_locks' });
export const SessionsNeedsUpdate = thisBrowser({ phase: 'unreadable', why: 'too_new' });
export const SessionsCantOpen = thisBrowser({ phase: 'unreadable', why: 'damaged' });
export const SessionsDisagree = thisBrowser({ phase: 'stopped', why: 'forked' });

// ── Encrypted chats: older messages, devices that are gone, leaving, starting over ──

const readers = [e2eeDevice(THIS_DEVICE, 's-this', true), e2eeDevice('d-desktop', 's-desktop')];
export const SessionsSendingOlder = settingsStory('sessions', {
  e2ee: { snapshot: e2eeSnapshot({ devices: [readers[0], { ...readers[1], sendingHistory: true }] }) },
});
/** A device that can still read, with no session left: it can be removed. */
export const SessionsSignedOutDevice = settingsStory('sessions', {
  e2ee: { snapshot: e2eeSnapshot({ devices: [...readers, e2eeDevice('d-old', null)] }) },
});

// ── Encrypted chats: the recovery key ──

const withRecoveryKey = e2eeSnapshot({ devices: [...readers, e2eeRecovery('r1')] });
const askToRemove = { selector: 'button[aria-label="Remove recovery key"]' };
const recoveryKeyStory = (options: Omit<FakeE2eeStory, 'snapshot'> = {}, story: StoryOptions = {}) =>
  settingsStory('sessions', { ...story, e2ee: { snapshot: withRecoveryKey, ...options } });

export const SessionsRecoveryKey = recoveryKeyStory();
export const SessionsRecoveryKeyLight = recoveryKeyStory({}, { mode: 'light' });
export const SessionsRecoveryKeyRemoveAsk = recoveryKeyStory({}, { click: askToRemove });
export const SessionsRecoveryKeyRemoving = recoveryKeyStory(
  { answer: 'never' },
  { click: askToRemove, extra: <PressLater text="Remove" /> },
);
export const SessionsRecoveryKeyRemoveFailed = recoveryKeyStory(
  { answer: null },
  { click: askToRemove, extra: <PressLater text="Remove" /> },
);

/** Holds the toast that shows, as a pointer resting on it does. */
function HoldToast(): null {
  useDriver([
    () => {
      const toast = document.querySelector('[data-kit-toast-region]');
      toast?.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, relatedTarget: document.body }));
      return toast !== null;
    },
  ]);
  return null;
}
/** Another device added a recovery key. */
export const SessionsRecoveryKeyAdded = settingsStory('sessions', {
  e2ee: {
    snapshot: { ...withRecoveryKey, tells: [{ id: 1, what: { type: 'device_added', device: 'r1', by: 'd-desktop' } }] },
  },
  extra: <HoldToast />,
});

const waitingBrowser = e2eeSnapshot({ phase: 'waiting', devices: [] });
const methods = ({ password = true, provider = false } = {}) =>
  http.get('/api/auth/methods', () =>
    HttpResponse.json({
      hasPassword: password,
      passwordSignIn: password,
      provider: provider ? { buttonText: 'Sign in with Authentik', linked: true, label: null } : null,
    }),
  );

/** Opens "Start over?", and with `password` types it and presses Start over. */
function StartOverOpen({ password }: { password?: string }): null {
  const button = (text: string, scope: string) => () => {
    const element = [...document.querySelectorAll<HTMLButtonElement>(`${scope}button`)].find(
      (node) => node.textContent === text && !node.disabled,
    );
    element?.click();
    return element !== undefined;
  };
  useDriver([
    button("I don't have my other devices", ''),
    wait(600),
    ...(password === undefined
      ? []
      : [
          () => {
            const input = document.querySelector<HTMLInputElement>('[role="dialog"] input');
            if (!input) return false;
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set?.call(input, password);
            input.dispatchEvent(new Event('input', { bubbles: true }));
            return true;
          },
          button('Start over', '[role="dialog"] '),
          wait(600),
        ]),
  ]);
  return null;
}

const startOverStory = (e2ee: Partial<FakeE2eeStory> = {}, password?: string, mode: ModeName = 'dark', ways = methods()) =>
  settingsStory('sessions', {
    mode,
    handlers: [ways],
    e2ee: { snapshot: waitingBrowser, ...e2ee },
    extra: <StartOverOpen password={password} />,
  });

export const SessionsStartOver = startOverStory();
export const SessionsStartOverLight = startOverStory({}, undefined, 'light');
export const SessionsStartOverNothingSealed = startOverStory({ warn: false });
export const SessionsStartOverProvider = startOverStory({}, undefined, 'dark', methods({ password: false, provider: true }));
export const SessionsStartOverBoth = startOverStory({}, undefined, 'dark', methods({ provider: true }));
export const SessionsStartOverWrongPassword = startOverStory(
  { startOver: { type: 'refused', status: 403, code: null } },
  'not-the-password',
);
export const SessionsStartOverWorking = startOverStory({ startOver: 'never' }, 'hunter2');
/** With a recovery key on the list, the apps are named above Start over. */
const waitingWithKey = e2eeSnapshot({ phase: 'waiting', devices: [e2eeRecovery('r1')] });
export const SessionsStartOverRecoveryKey = startOverStory({ snapshot: waitingWithKey });
export const SessionsStartOverRecoveryKeyProvider = startOverStory(
  { snapshot: waitingWithKey },
  undefined,
  'light',
  methods({ password: false, provider: true }),
);
/** A start over that did not go through yet: the button stays. */
export const SessionsStartingOver = thisBrowser({ phase: 'starting', startingOver: true });

/** The sign-out question as the frame hosts it, asked at once; with `press`, that button pressed. */
function LeaveAsked({ press }: { press?: string }): JSX.Element {
  const Ask = () => {
    const ask = useSignOutRequest();
    useDriver([
      wait(600),
      () => {
        ask();
        return true;
      },
      wait(600),
      () => {
        if (press === undefined) return true;
        const element = [...document.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')].find(
          (node) => node.textContent === press,
        );
        element?.click();
        return element !== undefined;
      },
      wait(400),
    ]);
    return null;
  };
  return (
    <SignOutQuestionHost run={() => new Promise<void>(() => {})}>
      <Ask />
    </SignOutQuestionHost>
  );
}

type LeaveOptions = Omit<FakeE2eeStory, 'snapshot'> & { mode?: ModeName; press?: string; snapshot?: E2eeSnapshot };
const leaveStory = ({ mode, press, snapshot = e2eeSnapshot(), ...e2ee }: LeaveOptions = {}) =>
  settingsStory('sessions', {
    mode,
    e2ee: { snapshot, ...e2ee },
    extra: <LeaveAsked press={press} />,
  });
const lastDevice = leaveStory;
export const SignOutLastDevice = lastDevice();
export const SignOutLastDeviceLight = lastDevice({ mode: 'light' });
export const SignOutLastDeviceLeaving = lastDevice({ press: 'Sign out and delete them' });

const twoReaders = e2eeSnapshot({ devices: readers });
/** Looking at the server's list after "Sign out" was confirmed. */
export const SignOutChecking = leaveStory({ snapshot: twoReaders, check: 'never', press: 'Sign out' });
/** The server's list says this is the last device, which this tab had not heard. */
export const SignOutLastDeviceFromServer = leaveStory({
  snapshot: twoReaders,
  check: { type: 'last_device' },
  press: 'Sign out',
});
export const SignOutSendingOlder = leaveStory({
  snapshot: e2eeSnapshot({ devices: [readers[0], { ...readers[1], sendingHistory: true }] }),
});
export const SignOutSendingOlderLight = leaveStory({
  mode: 'light',
  snapshot: e2eeSnapshot({ devices: [readers[0], { ...readers[1], sendingHistory: true }] }),
});
export const SignOutStoppedBrowser = leaveStory({
  snapshot: e2eeSnapshot({ phase: 'stopped', why: 'started_over', devices: [] }),
});

/** Signs the other device out, with a removal the server did not take. */
function SignOutOther(): null {
  useDriver([
    wait(600),
    () => {
      const button = document.querySelector<HTMLButtonElement>('button[aria-label="Sign out of Semaphore Desktop on Windows"]');
      button?.click();
      return button !== null;
    },
    wait(400),
  ]);
  return null;
}
export const SessionsSignedOutStillListed = settingsStory('sessions', {
  e2ee: {
    snapshot: twoReaders,
    answer: { type: 'refused', status: 400, code: null },
  },
  handlers: [http.delete('/api/auth/sessions/:id', () => HttpResponse.json({ message: 'ok' }))],
  extra: <SignOutOther />,
});

// ── Sessions on a server with its own sign-in provider ───────────────────────

const signInMethods = ({ linked = false, hasPassword = true, passwordSignIn = true, label = 'alex@example.com' } = {}) =>
  http.get('/api/auth/methods', () =>
    HttpResponse.json({
      hasPassword,
      passwordSignIn,
      provider: { buttonText: 'Sign in with Authentik', linked, label: linked ? label : null },
    }),
  );

const signInStory = (methods: HttpHandler, options: StoryOptions = {}) =>
  settingsStory('sessions', { ...options, handlers: [...(options.handlers ?? []), methods, oidcSettings()] });

const connectButton = { selector: 'button', text: 'Connect' };

export const SessionsSignInNotConnected = signInStory(signInMethods());
export const SessionsSignInConnected = signInStory(signInMethods({ linked: true }));
export const SessionsSignInConnectedLight = signInStory(signInMethods({ linked: true }), { mode: 'light' });
export const SessionsSignInNoPassword = signInStory(signInMethods({ linked: true, hasPassword: false }));
export const SessionsSignInPasswordsOff = signInStory(signInMethods({ linked: true, passwordSignIn: false }));
export const SessionsSignInLongName = signInStory(
  signInMethods({ linked: true, label: 'maximilian.alexander.featherstonehaugh-of-the-north@a-very-long-household-domain.example.org' }),
);
export const SessionsSignInLoading = signInStory(pending('/api/auth/methods'));
export const SessionsSignInError = signInStory(failing('/api/auth/methods'));
export const SessionsSignInConnectDialog = signInStory(signInMethods(), { click: connectButton });
export const SessionsSignInDisconnectDialog = signInStory(signInMethods({ linked: true }), {
  click: { selector: 'button', text: 'Disconnect' },
});

/** Opens Connect, types a password and continues: the server refuses it. */
function WrongPassword(): null {
  const button = (text: string) => () => {
    const element = Array.from(document.querySelectorAll<HTMLButtonElement>('button')).find(
      (candidate) => candidate.textContent === text && !candidate.disabled,
    );
    element?.click();
    return element !== undefined;
  };
  useDriver([
    button('Connect'),
    () => {
      const input = document.querySelector<HTMLInputElement>('[role="dialog"] input');
      if (!input) return false;
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set?.call(input, 'not-the-password');
      input.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    },
    button('Continue'),
    wait(400),
  ]);
  return null;
}

export const SessionsSignInWrongPassword = signInStory(signInMethods(), {
  handlers: [
    http.post('/api/auth/oidc/start-linked', () => HttpResponse.json({ statusCode: 403 }, { status: 403 })),
  ],
  extra: <WrongPassword />,
});

/** In a call (Squad Up): the call bar under the sections at compact and wide, above the bottom on a phone. */
export const InCall = settingsStory('appearance', { inCall: true });

/** In a call, a phone's list. */
export const InCallList = settingsStory(null, { inCall: true });

/** Get the app on Windows: the download and the unsigned installer's warning. */
export const AppWindows = onDevice(settingsStory('app'), 'windows');

/** Get the app on Linux: the AppImage and the releases page. */
export const AppLinux = onDevice(settingsStory('app'), 'linux');

/** Get the Android app. */
export const AppAndroid = onDevice(settingsStory('app'), 'android');

/** Android where the browser can also install the web app: both. */
export const AppAndroidAndWebInstall = withWebInstall(onDevice(settingsStory('app'), 'android'));

/** No native app (a Mac), but the browser can install the web app. */
export const AppWebInstallOnly = withWebInstall(onDevice(settingsStory('app'), 'mac'));

/** Get the app on Linux, light. */
export const AppLinuxLight = onDevice(settingsStory('app', { mode: 'light' }), 'linux');

/** A phone's list with the Get the app row. */
export const AppList = onDevice(settingsStory(null), 'android');

/** Notifications in Safari on an iPhone: they need the app on the Home Screen first. */
export const NotificationsIphoneSafari = onDevice(settingsStory('notifications', { path: '/settings/notifications' }), 'iphone');

/** Notifications in the app on an iPhone's Home Screen: the iPhone's words. */
export const NotificationsIphoneInstalled = onHomeScreen(onDevice(settingsStory('notifications'), 'iphone'));
