/**
 * An encrypted 1:1 (#1576), the real screen in the real frame on a fake device (`fixtures/e2ee`): every box above or
 * instead of the composer, the lines in the chat, the header's mark, the details and the dialogs.
 */
import { useEffect, useState, type JSX } from 'react';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { IncomingCallProvider } from '../../contexts/IncomingCallContext';
import { E2eeSourceContext } from '../../data/e2eeDevices';
import type { ChatView, E2eeSnapshot } from '../../e2ee/device';
import { EditConflict } from '../../shell/lounge/screens/chat/ChatRow';
import { DM_CONVERSATION_PATH, INBOX_PATH, MENTIONS_PATH, LOUNGE_ROUTES } from '../../shell/loungeRoutes';
import { LoungeFrame } from '../../shell/lounge/frame/LoungeFrame';
import type { ModeName } from '../../theme/derive/derivePalette';
import { defineComponent } from '../fixtures/componentStory';
import { createFakeE2ee, e2eeChatView, e2eeLine, e2eeSnapshot, type FakeAnswers } from '../fixtures/e2ee';
import { KitFrameStage } from '../fixtures/kitStory';
import { loungeCommunityHandlers } from '../fixtures/loungeCommunityHandlers';
import { loungeInboxHandlers } from '../fixtures/loungeInbox';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { useRouterAt } from '../fixtures/useRouterAt';

const route = LOUNGE_ROUTES.find((candidate) => candidate.path === DM_CONVERSATION_PATH)!;
const CHAT = 'dm-gracie';
const THEM = 'u-gracie';
const LONG = 'Priscilla Featherstonehaugh-Cholmondeley';
const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

/** Fields laid over message 1 to 4, and further messages (newest) of one's own or theirs. */
interface Rows {
  over?: Record<number, object>;
  more?: readonly object[];
}

function handlers(name: string, rows: Rows = {}, sealedFrom = false): HttpHandler[] {
  const person = (id: string) => ({
    id,
    username: id === 'me' ? 'alexk' : 'gracie',
    displayName: id === 'me' ? null : name,
    avatarUrl: null,
    status: null,
  });
  const member = (id: string) => ({ id: `m-${id}`, userId: id, joinedAt: ago(9000), user: person(id) });
  const message = (n: number, authorId: string, minutes: number, text: string) => ({
    id: `enc-${n}`,
    channelId: null,
    directMessageGroupId: CHAT,
    authorId,
    spans: [{ type: 'PLAINTEXT', text }],
    attachments: [],
    reactions: [],
    sentAt: ago(minutes),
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
    // After the chat was turned on, what was written is sealed, and open here
    ...(sealedFrom && minutes < 60 ? { sealedState: opened('open') } : {}),
    ...rows.over?.[n],
  });
  const more = (rows.more ?? []).map((extra, i) => ({
    ...message(10 + i, 'me', 2 - i * 0.1, ''),
    ...extra,
  }));
  return [
    http.get('/api/instance/settings/public', () =>
      HttpResponse.json({
        name: 'Semaphore',
        registrationMode: 'INVITE_ONLY',
        maxFileSizeBytes: 25 * 1024 * 1024,
        maxMessageLength: 4000,
        gifSearchEnabled: true,
        encryptedDms: true,
        oidc: null,
      }),
    ),
    http.get('/api/direct-messages/:id', () =>
      HttpResponse.json({
        id: CHAT,
        isGroup: false,
        name: null,
        createdAt: ago(9000),
        members: [member('me'), member(THEM)],
        lastMessage: null,
      }),
    ),
    http.get('/api/messages/group/:groupId', () =>
      HttpResponse.json({
        messages: [
          ...[...more].reverse(),
          message(4, THEM, 4, 'your turn to bring the controller'),
          message(3, 'me', 30, 'perfect, see you at eight'),
          message(2, 'me', 90, 'the good ones?'),
          message(1, THEM, 1500, 'bringing the good snacks friday'),
        ],
        continuationToken: undefined,
      }),
    ),
    http.get('/api/users/:id', ({ params }) => (params.id === 'profile' ? undefined : HttpResponse.json(person(String(params.id))))),
    http.get('/api/users/blocked/:userId', () => HttpResponse.json({ blocked: false })),
    http.get('/api/dm-groups/:dmGroupId/voice-presence', () => HttpResponse.json({ dmGroupId: CHAT, users: [], count: 0 })),
  ];
}

const opened = (state: 'open' | 'waiting' | 'damaged' | 'too_new') => ({
  state,
  keyRef: null,
  revision: 0,
  device: 'device-of-them',
});
const sealedRow = (state: 'open' | 'waiting' | 'damaged' | 'too_new') => ({ sealedState: opened(state), spans: [] });
const failed = (text: string, sendBlocked: object) => ({
  authorId: 'me',
  spans: [{ type: 'PLAINTEXT', text }],
  sendStatus: 'failed',
  clientNonce: `nonce-${text}`,
  sendBlocked,
});

/** Presses, one after another, the buttons a state is behind (by `aria-label` or the start of their text). */
function usePresses(labels: readonly string[]) {
  useEffect(() => {
    let step = 0;
    let frames = 0;
    let handle = 0;
    const look = () => {
      const button = Array.from(document.querySelectorAll<HTMLElement>('button, [role="button"]')).find(
        (b) => b.getAttribute('aria-label') === labels[step] || b.textContent?.trim().startsWith(labels[step]),
      );
      // Not while it can't be pressed; "Details" already open is left open
      if (button && button.getAttribute('aria-disabled') !== 'true' && !button.hasAttribute('disabled')) {
        if (button.getAttribute('aria-pressed') !== 'true') button.click();
        step += 1;
        frames = 0;
      }
      // Bounded: what never shows is left unpressed
      if (step < labels.length && ++frames < 600) handle = requestAnimationFrame(look);
    };
    if (labels.length > 0) handle = requestAnimationFrame(look);
    return () => cancelAnimationFrame(handle);
  }, [labels]);
}

/** Puts two files in the composer's tray, then does what happens next. */
function useQueuedFiles(then: (() => void) | undefined) {
  useEffect(() => {
    if (!then) return;
    let frames = 0;
    let handle = 0;
    const look = () => {
      const input = document.querySelector<HTMLInputElement>('input[type="file"]');
      if (input) {
        const files = new DataTransfer();
        files.items.add(new File(['x'], 'friday-plan.txt', { type: 'text/plain' }));
        files.items.add(new File(['x'], 'snacks.pdf', { type: 'application/pdf' }));
        input.files = files.files;
        input.dispatchEvent(new Event('change', { bubbles: true }));
        handle = requestAnimationFrame(then);
        return;
      }
      if (++frames < 600) handle = requestAnimationFrame(look);
    };
    handle = requestAnimationFrame(look);
    return () => cancelAnimationFrame(handle);
  }, [then]);
}

interface State extends FakeAnswers {
  view?: Partial<ChatView> | null;
  snapshot?: Partial<E2eeSnapshot>;
  press?: readonly string[];
  /** Files are queued first; the chat turns encrypted after. */
  filesFirst?: boolean;
  name?: string;
  mode?: ModeName;
  rows?: Rows;
  /** Another screen than the conversation: the inbox or the mentions tab. */
  path?: typeof INBOX_PATH | typeof MENTIONS_PATH;
  /** Typed before the screen opens. */
  draft?: string;
}

const NOTHING: readonly string[] = [];

function Screen({ state }: { state: State }): JSX.Element {
  const chats = (view: State['view']): E2eeSnapshot['chats'] => {
    const held: Record<string, ChatView> = {};
    if (view !== null) held[CHAT] = e2eeChatView({ with: THEM, ...view });
    return held;
  };
  const [{ source, encrypt }] = useState(() => {
    const source = createFakeE2ee(e2eeSnapshot({ ...state.snapshot, chats: chats(state.filesFirst ? null : state.view) }), state);
    return { source, encrypt: state.filesFirst ? () => source.set({ chats: chats(state.view) }) : undefined };
  });
  useState(() => {
    if (state.draft === undefined) return;
    sessionStorage.setItem('semaphore:composerDraftOwner', 'me');
    sessionStorage.setItem(`semaphore:composerDraft:dm:${CHAT}`, state.draft);
  });
  const ready = useRouterAt(state.path ?? `/direct-messages/${CHAT}`);
  const shown = state.path ? LOUNGE_ROUTES.find((candidate) => candidate.path === state.path)! : route;
  usePresses(state.press ?? NOTHING);
  useQueuedFiles(encrypt);
  return (
    <E2eeSourceContext.Provider value={source}>
      {ready && (
        <KitFrameStage mode={state.mode ?? 'dark'}>
          <IncomingCallProvider>
            <div style={{ display: 'contents' }}>
              <LoungeFrame choice={{ route: shown, params: state.path ? {} : { dmGroupId: CHAT } }} rootRef={{ current: null }} />
            </div>
          </IncomingCallProvider>
        </KitFrameStage>
      )}
    </E2eeSourceContext.Provider>
  );
}

/** An inbox with an encrypted chat: its last message isn't open here, and a mention from one says no words. */
function encryptedInbox(): HttpHandler[] {
  const user = (id: string, name: string) => ({ id: `m-${id}`, userId: id, joinedAt: ago(9000), user: { id, username: name, displayName: null, avatarUrl: null, status: null } });
  const dm = (id: string, other: string, lastMessage: object) => ({
    id,
    isGroup: false,
    name: null,
    createdAt: ago(9000),
    members: [user('me', 'alexk'), user(`u-${other}`, other)],
    lastMessage,
  });
  const stand = [{ type: 'PLAINTEXT', text: 'New encrypted message' }];
  return [
    http.get('/api/direct-messages', () =>
      HttpResponse.json([
        dm(CHAT, 'gracie', { id: 'l1', authorId: THEM, sentAt: ago(1), spans: stand, sealed: 'AAAA', revision: 0 }),
        dm('dm-kwam3', 'kwam3', { id: 'l3', authorId: 'u-kwam3', sentAt: ago(1600), spans: [{ type: 'PLAINTEXT', text: 'gg' }] }),
      ]),
    ),
    http.get('/api/notifications', () =>
      HttpResponse.json({
        notifications: [
          {
            id: 'n1',
            type: 'USER_MENTION',
            userId: 'me',
            messageId: 'l1',
            channelId: null,
            directMessageGroupId: CHAT,
            communityId: null,
            authorId: THEM,
            parentMessageId: null,
            read: false,
            dismissed: false,
            createdAt: ago(1),
            author: { id: THEM, username: 'gracie', displayName: null, avatarUrl: null },
            message: { id: 'l1', spans: stand },
          },
        ],
        total: 1,
        unreadCount: 1,
      }),
    ),
  ];
}

const story = (state: State = {}) =>
  defineComponent(bigCommunityScenario, () => <Screen state={state} />, {
    maxWidth: false,
    extraHandlers: [
      ...handlers(state.name ?? 'gracie', state.rows, state.view?.mode === 'encrypted'),
      ...(state.path ? encryptedInbox() : []),
      ...loungeInboxHandlers,
      ...loungeCommunityHandlers,
    ],
  });

const onByMe = [e2eeLine(1, 'on', 'me', ago(60))];
const offByThem = [e2eeLine(1, 'on', THEM, ago(100)), e2eeLine(2, 'off', THEM, ago(10))];
const encrypted: Partial<ChatView> = { mode: 'encrypted', lines: onByMe };
const asked = (user: string): Partial<ChatView> => ({
  mode: 'asked',
  lines: offByThem,
  asked: { user, device: 'device-of-them', record: { number: 2, hash: 'h' } },
});
const tell = (what: E2eeSnapshot['tells'][number]['what']) => ({ tells: [{ id: 1, what }] });
const details = ['Details'] as const;

/** Not encrypted: nothing changes in the chat. */
export const Off = story();
export const TurningOn = story({ view: { turning: 'on' } });
export const OnByMe = story({ view: encrypted });
export const OnByMeLight = story({ view: encrypted, mode: 'light' });
export const OnByThem = story({ view: { mode: 'encrypted', lines: [e2eeLine(1, 'on', THEM, ago(60))] } });
export const TurningOff = story({ view: { ...encrypted, turning: 'off' } });
export const Asked = story({ view: asked(THEM) });
export const AskedLight = story({ view: asked(THEM), mode: 'light' });
export const AskedLongName = story({ view: asked(THEM), name: LONG });
export const OffElsewhere = story({ view: asked('me') });
export const Finishing = story({ view: { finishing: true } });
export const Waiting = story({ view: encrypted, snapshot: { phase: 'waiting' } });
export const WaitingLight = story({ view: encrypted, snapshot: { phase: 'waiting' }, mode: 'light' });
export const StoppedStartedOver = story({ view: encrypted, snapshot: { phase: 'stopped', why: 'started_over' } });
export const StoppedForked = story({ view: encrypted, snapshot: { phase: 'stopped', why: 'forked' } });
export const StoppedRemoved = story({ view: encrypted, snapshot: { phase: 'stopped', why: 'removed' } });
export const NoKeys = story({ view: encrypted, snapshot: { phase: 'unreadable', why: 'unreadable' }, noEngine: 'no_keys' });
export const TooOld = story({ view: encrypted, snapshot: { phase: 'stopped', why: 'no_web_locks' }, noEngine: 'too_old' });
export const TooNew = story({ view: { ...encrypted, tooNew: true } });
export const SettingsChanged = story({ view: encrypted, snapshot: tell({ type: 'settings_changed', chat: CHAT }) });
export const StartedOverLine = story({ view: encrypted, snapshot: tell({ type: 'started_over', user: THEM, count: 1 }) });
export const StartedOverDialog = story({
  view: encrypted,
  snapshot: tell({ type: 'started_over', user: THEM, count: 1 }),
  press: ['gracie started over'],
});
export const NobodyCanRead = story({ view: { ...encrypted, nobodyCanRead: true } });
export const FilesInTray = story({ view: encrypted, filesFirst: true });
export const CallDialog = story({ view: encrypted, press: ['Start call'] });

export const DetailsOff = story({ press: details });
export const DetailsNotReady = story({ snapshot: tell({ type: 'could_not_turn_on', chat: CHAT, why: 'E2EE_PEOPLE_NOT_READY' }), press: details });
export const DetailsNotConfirmed = story({ snapshot: { phase: 'waiting' }, press: details });
export const DetailsTurningOn = story({ view: { turning: 'on' }, press: details });
export const DetailsOn = story({ view: encrypted, press: details });
export const DetailsOnLight = story({ view: encrypted, press: details, mode: 'light' });
export const DetailsFailedOn = story({ snapshot: tell({ type: 'could_not_turn_on', chat: CHAT, why: '500' }), press: details });
export const DetailsFailedOff = story({ view: encrypted, snapshot: tell({ type: 'could_not_turn_off', chat: CHAT }), press: details });
export const AskOnDialog = story({ press: ['Details', 'Encrypt this chat'] });
export const AskOffDialog = story({ view: encrypted, press: ['Details', 'Turn off'] });

const theirs = (state: 'waiting' | 'damaged' | 'too_new') => ({ over: { 4: sealedRow(state) } });
export const RemovedDevice = story({ view: encrypted, removedDevices: [`${THEM} device-of-them`] });
export const DeviceNote = story({ view: encrypted, removedDevices: [`${THEM} device-of-them`], press: ['Sent from a removed device'] });
export const PlainNote = story({ view: encrypted, rows: { over: { 4: { sealedState: undefined } } }, press: ['Not encrypted'] });
export const NotEncryptedMark = story({ view: encrypted, rows: { over: { 4: { sealedState: undefined } } } });
export const WaitingRow = story({ view: encrypted, rows: theirs('waiting') });
export const DamagedRow = story({ view: encrypted, rows: theirs('damaged') });
export const DamagedAgain = story({ view: encrypted, rows: theirs('damaged'), press: ['Try again'] });
export const DamagedWhy = story({ view: encrypted, rows: theirs('damaged'), press: ['What happened?'] });
export const NewerRow = story({ view: encrypted, rows: theirs('too_new') });
export const QuoteOfOpen = story({
  view: encrypted,
  rows: { over: { 4: { replyToId: 'enc-3', replyTo: { id: 'enc-3', authorId: null, spans: [], sealed: true, deletedAt: null, attachments: [] } } } },
});
export const QuoteOfWaiting = story({
  view: encrypted,
  rows: { over: { 4: { replyToId: 'enc-gone', replyTo: { id: 'enc-gone', authorId: null, spans: [], sealed: true, deletedAt: null, attachments: [] } } } },
});

const unsent = (...blocked: object[]) => ({
  view: encrypted,
  rows: { more: blocked.map((why, i) => failed(`message ${i + 1}`, why)) },
});
export const UnsentStartedOver = story(unsent({ why: 'started_over', user: THEM }, { why: 'started_over', user: THEM }));
export const UnsentChecking = story(unsent({ why: 'checking', user: THEM }, { why: 'server_lost', user: THEM }));
export const UnsentRemoving = story(unsent({ why: 'removing' }, { why: 'no_record' }));
export const UnsentNoList = story(unsent({ why: 'no_list', user: THEM }, { why: 'waiting' }));
export const UnsentTurningOn = story({ ...unsent({ why: 'turning_on' }), view: { turning: 'on' } });
export const UnsentCouldNot = story(unsent({ why: 'could_not_send' }, { why: 'too_new' }));
export const UnsentLongName = story({ ...unsent({ why: 'started_over', user: THEM }), name: LONG });

const offer = (user: string) => ({ user, head: null, claims: [], claims_over: true, offered: null });
const forked = { view: { ...encrypted, offers: [offer('me')] as never }, snapshot: { phase: 'stopped', why: 'forked' } } as const;
export const ForkedWithOffer = story(forked);
export const UseDevicesDialog = story({ ...forked, press: ['Use the devices the server has now'] });
export const DetailsAsked = story({ view: asked(THEM), press: details });
export const DetailsTurningOff = story({ view: { ...encrypted, turning: 'off' }, press: details });
export const TooLongToSend = story({ view: encrypted, draft: 'a long one '.repeat(20000) });
export const Inbox = story({ view: encrypted, path: INBOX_PATH });
export const Mentions = story({ view: encrypted, path: MENTIONS_PATH });

const Conflicts = () => (
  <KitFrameStage mode="dark">
    <div style={{ display: 'grid', gap: 32, padding: 16, maxWidth: 560 }}>
      <EditConflict stored="see you at nine instead" saving={false} onKeep={() => {}} onSave={() => {}} />
      <EditConflict stored={null} saving={false} onKeep={() => {}} onSave={() => {}} />
    </div>
  </KitFrameStage>
);
export const EditedElsewhere = () => <Conflicts />;
