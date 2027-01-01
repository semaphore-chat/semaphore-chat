/**
 * A browser's encryption device as the screens see it, without an engine: a
 * snapshot to draw and canned answers to the taps. For stories and tests.
 */
import { QuestionMemory, type E2eeSource } from '../../data/e2eeDevices';
import type { ChatView, E2eeSnapshot, E2eeWaiting, RecordLine, TapAnswer } from '../../e2ee/device';

export const THIS_DEVICE = 'device-this';

export function e2eeWaiting(id: string, sessionId: string, more: Partial<E2eeWaiting> = {}): E2eeWaiting {
  return { id, sessionId, ask: 'ask', lastUsedAt: null, consent: `consent-${id}`, ...more };
}

export function e2eeDevice(id: string, sessionId: string | null, thisDevice = false) {
  return {
    id,
    sessionId,
    thisDevice,
    role: 'app' as const,
    addedBy: THIS_DEVICE,
    removing: false,
    sendingHistory: false,
  };
}

/** A recovery key on the list. */
export function e2eeRecovery(id: string) {
  return { ...e2eeDevice(id, null), role: 'recovery' as const };
}

/** A chat as the device tells of it: readable unless said otherwise. */
export function e2eeChatView(more: Partial<ChatView> = {}): ChatView {
  return {
    with: 'them',
    mode: 'readable',
    asked: null,
    turning: null,
    finishing: false,
    seen: { encrypted: (more.mode ?? 'readable') !== 'readable', restarts: {} },
    lines: [],
    restarts: [],
    nobodyCanRead: false,
    checked: true,
    offers: [],
    ...more,
  };
}

export function e2eeLine(number: number, kind: RecordLine['kind'], user: string, at: string | null = null): RecordLine {
  return { number, kind, user, device: `device-of-${user}`, at };
}

export function e2eeSnapshot(more: Partial<E2eeSnapshot> = {}): E2eeSnapshot {
  return {
    phase: 'listed',
    why: null,
    deviceId: THIS_DEVICE,
    devices: [e2eeDevice(THIS_DEVICE, 's-this', true)],
    waiting: [],
    tells: [],
    startingOver: false,
    lastingStorage: true,
    leader: null,
    chats: {},
    finishingUnknown: false,
    saves: 1,
    unanswered: false,
    ...more,
  };
}

export interface FakeE2ee extends E2eeSource {
  set(more: Partial<E2eeSnapshot>): void;
  /** Every tap, in order. */
  readonly taps: unknown[][];
}

export interface FakeAnswers {
  /** What a tap answers; `'never'` leaves it unanswered. By default every tap is taken. */
  answer?: TapAnswer | null | 'never';
  /** Whether a taken yes leaves the waiting ones at once. A no never does: the engine first ends that session. */
  settles?: boolean;
  /** Called on a taken no, to end the session in a story. */
  onNo?: (device: string, set: FakeE2ee['set']) => void;
  /** Whether starting over warns that messages are lost. */
  warn?: boolean;
  /** What the look before signing out answers, when not `answer`. */
  check?: TapAnswer | 'never';
  /** What starting over answers once proven. */
  startOver?: TapAnswer | 'never';
  /** What a browser without an engine is told; by default it may write. */
  noEngine?: 'finishing_setup' | 'no_keys' | 'too_old';
  /** As `user device`. */
  removedDevices?: readonly string[];
  /** That browser is told the server has records of the chat. */
  encryptedRecords?: boolean;
}

export function createFakeE2ee(snapshot: E2eeSnapshot, { answer = { type: 'none' }, settles = true, onNo, warn = true, startOver = { type: 'done' }, check, noEngine, encryptedRecords = false, removedDevices = [] }: FakeAnswers = {}): FakeE2ee {
  let current = snapshot;
  const listeners = new Set<() => void>();
  const set = (more: Partial<E2eeSnapshot>) => {
    current = { ...current, ...more };
    for (const listener of listeners) listener();
  };
  const taps: unknown[][] = [];
  let allowed = false;
  const removed: ReadonlySet<string> = new Set(removedDevices);
  const tap = (entry: unknown[], device?: string): Promise<TapAnswer | null> => {
    taps.push(entry);
    if (answer === 'never') return new Promise(() => {});
    if (device !== undefined && (answer?.type === 'none' || (entry[0] === 'no' && answer?.type === 'unlisted'))) {
      if (entry[0] === 'no') onNo?.(device, set);
      else if (settles) set({ waiting: current.waiting.filter((item) => item.id !== device) });
    }
    return Promise.resolve(answer);
  };
  return {
    memory: new QuestionMemory(),
    taps,
    set,
    getSnapshot: () => current,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    yes: (device, consent, history) => tap(['yes', device, consent, history], device),
    no: (device) => tap(['no', device], device),
    dismiss: (id) => tap(['dismiss', id]),
    signOut: (choice) => {
      if (choice !== 'check' || check === undefined) return tap(['signOut', choice]);
      taps.push(['signOut', choice]);
      return check === 'never' ? new Promise(() => {}) : Promise.resolve(check);
    },
    remove: async (devices) => {
      const result = await tap(['remove', devices]);
      return result?.type === 'none' ? { type: 'done' } : result;
    },
    sendHistory: (device) => tap(['history', device]),
    turn: (chat, withUser, on) => tap(['turn', chat, withUser, on]),
    cancelTurn: (chat, withUser) => tap(['cancelTurn', chat, withUser]),
    // A choice that is taken opens the chat, as the engine's would
    writeReadable: async (chat, withUser, record) => {
      const result = await tap(['writeReadable', chat, withUser, record]);
      const view = current.chats[chat];
      if (result?.type === 'none' && view) {
        set({ chats: { ...current.chats, [chat]: { ...view, mode: 'readable', asked: null } } });
      }
      return result;
    },
    openChat: (chat, withUser) => void taps.push(['openChat', chat, withUser]),
    thatWasMe: () => tap(['thatWasMe']),
    again: () => void taps.push(['again']),
    useServerDevices: (offer, message) => tap(['useDevices', offer, ...(message ? [message] : [])]),
    removed: () => removed,
    subscribeRemoved: () => () => {},
    need: () => (current.phase === 'off' ? 'none' : 'engine'),
    withoutEngine: async (_why, _user, chat) => {
      if (!noEngine || allowed) return { leave: {} as never };
      taps.push(['withoutEngine', chat]);
      return { blocked: noEngine, encrypted: encryptedRecords };
    },
    allowWithoutEngine: (user, chat) => {
      allowed = true;
      taps.push(['allowWithoutEngine', user, chat]);
    },
    startOver: async (proof) => {
      taps.push(['startOver', proof]);
      if (proof === null) return { type: 'needs_proof', warn: warn };
      return startOver === 'never' ? new Promise(() => {}) : startOver;
    },
  };
}
