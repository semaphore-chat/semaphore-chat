/**
 * An encrypted 1:1 (#1576), the real screen in the real frame on a fake device (`fixtures/e2ee`): every box above or
 * instead of the composer, the lines in the chat, the header's mark, the details and the dialogs.
 */
import { useEffect, useState, type JSX } from 'react';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { IncomingCallProvider } from '../../contexts/IncomingCallContext';
import { E2eeSourceContext } from '../../data/e2eeDevices';
import type { ChatView, E2eeSnapshot } from '../../e2ee/device';
import { DM_CONVERSATION_PATH, LOUNGE_ROUTES } from '../../shell/loungeRoutes';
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

function handlers(name: string): HttpHandler[] {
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
  });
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
  const ready = useRouterAt(`/direct-messages/${CHAT}`);
  usePresses(state.press ?? NOTHING);
  useQueuedFiles(encrypt);
  return (
    <E2eeSourceContext.Provider value={source}>
      {ready && (
        <KitFrameStage mode={state.mode ?? 'dark'}>
          <IncomingCallProvider>
            <div style={{ display: 'contents' }}>
              <LoungeFrame choice={{ route, params: { dmGroupId: CHAT } }} rootRef={{ current: null }} />
            </div>
          </IncomingCallProvider>
        </KitFrameStage>
      )}
    </E2eeSourceContext.Provider>
  );
}

const story = (state: State = {}) =>
  defineComponent(bigCommunityScenario, () => <Screen state={state} />, {
    maxWidth: false,
    extraHandlers: [...handlers(state.name ?? 'gracie'), ...loungeInboxHandlers, ...loungeCommunityHandlers],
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
