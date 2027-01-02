/**
 * The engine of this browser's device: it keeps the keys and the device list
 * right by carrying out the tasks of the rules, which decide everything.
 *
 * One tab per user runs it, the one holding the Web Lock; the others follow
 * what it says and take over when it closes. Everything that changes the state
 * runs in one loop, one piece at a time, and nothing is acted on before the
 * state it came from is stored.
 *
 * Never logged or sent: private keys, note contents.
 */
import { e2ee } from '@semaphore-chat/shared';
import type { EeDeviceDto, EeKeyDto, EeMeResponseDto } from '../../api-client/types.gen';
import { logger } from '../../utils/logger';
import {
  generateDeviceKeys,
  openNote,
  openSeal,
  sealKey,
  signConsent,
  signSession,
  writeEntry,
  writeFirstEntry,
  writeNote,
  type DeviceKeys,
  type StoredDeviceKeys,
} from '../crypto';
import {
  apply,
  askAbout,
  chat as chatOf,
  consentFactOf,
  listFactOf,
  isAppDevice,
  mayHandOver,
  mayRepair,
  mode,
  nobodyCanRead,
  devicesOffer,
  type DevicesOffer,
  newState,
  note,
  noteOwed,
  chatIds,
  drafts,
  finishing,
  finishingUnknown,
  noteFactOf,
  own,
  person,
  seen,
  counts,
  stoppedBy,
  todo,
  type Action,
  type Answer,
  type ConsentFact,
  type Event,
  type Head,
  type List,
  type Point,
  type State,
  type Task,
  type Unsaved,
} from '../rules';
import { Outbox, type OutboxHost, type SendRequest } from '../chat/outbox';
import type { DeviceApi, ListProof, Reply } from './api';
import {
  boundedApi,
  CHAT_CALL_MS,
  deleteOwnSeal,
  fetchRecords,
  handBackEntries,
  handBackList,
  handBackRecords,
  refusal,
  signRecord,
  namedHead,
  takeHeader,
  type HeadUnknown,
  type ChatHost,
  type Outcome,
  type TabHeader,
} from './chatTasks';
import { ListBook, sameLists, type AcceptedPeople } from './lists';
import { Repair, type RepairHost } from './repair';
import {
  OFF_SNAPSHOT,
  type ChatView,
  type E2eeDevice,
  type E2eeSnapshot,
  type E2eeWaiting,
  type E2eeWhy,
  type TapAnswer,
} from './snapshot';
import {
  StaleStateError,
  type DeviceStore,
  type HistoryMarks,
  type ListBytes,
  type Loaded,
  type RecordPatch,
  type Registration,
} from './store';

/** The pauses before trying again after no answer, a 429 or a 5xx. After the last one, only something new tries again. */
export const RETRY_PAUSES_MS = [1_000, 2_000, 5_000, 15_000, 60_000, 300_000];

/** How long a tab waits for the tab that does the work to answer a tap. */
export const TAP_TIMEOUT_MS = 10_000;

/** For a tap that waits for the server: removing a device, starting over. */
export const LONG_TAP_MS = 30_000;

/** How long leaving may take, and of that, telling the server. */
export const SIGN_OUT_TAP_MS = 6_000;
export const SIGN_OUT_SERVER_MS = 3_000;

/** How many older keys are sealed at a time, and read in one request. */
export const HISTORY_BATCH = 300;
const KEY_REFS_PER_READ = 100;

/** The longest a browser's timer holds: a longer one fires at once. */
const MAX_TIMER_MS = 2 ** 31 - 1;
/** The most headers and messages of other tabs that wait. */
const MAX_HEADERS = 500;
/** The most headers kept until their writer's head is known. */
export const MAX_HELD_HEADERS = 200;
const MAX_UNANSWERED = 200;
/** The most open chats a tab remembers, to have them read again. */
export const MAX_OPEN_CHATS = 50;


export interface EngineDeps {
  readonly userId: string;
  readonly store: DeviceStore;
  readonly api: DeviceApi;
  /** The session of the access token, or null when it is not this user's. */
  readonly session: () => string | null;
  /** The id of the socket's connection, or null while there is none. Without it nothing is repaired. */
  readonly socket?: () => string | null;
  /** Null where the browser has no Web Locks: the engine does not run then. */
  readonly locks: LockManager | null;
  readonly channel?: () => BroadcastChannel | null;
  /** Ask the browser to keep the storage; null where it can't be asked. */
  readonly persist?: () => Promise<boolean | null>;
  readonly pauses?: readonly number[];
  readonly tapTimeout?: number;
  /** How long sign-out waits for the server. */
  readonly signOutServer?: number;
  readonly historyBatch?: number;
  /** How long a call about a chat may take. */
  readonly callTimeout?: number;
}

interface Retry {
  attempts: number;
  due: number;
}

interface Waiting {
  readonly row: EeDeviceDto;
  readonly consent: ConsentFact;
}

/**
 * `check` answers what has to be asked first and changes nothing; `ask` leaves if nothing has to be
 * asked; `keep` and `delete` are what the person chose.
 */
export type SignOutChoice = 'check' | 'ask' | 'keep' | 'delete';

/** How often leaving reads the list and decides again, when the list moved on meanwhile. */
const LEAVE_ROUNDS = 3;

/** What a person tapped, in any tab. */
type Tap =
  | { what: 'yes'; device: string; consent: string; history: boolean }
  | { what: 'no'; device: string }
  | { what: 'dismiss'; id: number }
  | { what: 'sign_out'; choice: SignOutChoice }
  | { what: 'remove'; devices: readonly string[] }
  | { what: 'history'; device: string }
  | { what: 'start_over'; proof: ListProof | null }
  | { what: 'that_was_me' }
  | { what: 'turn'; chat: string; with: string; on: boolean }
  | { what: 'cancel_turn'; chat: string; with: string }
  | { what: 'write_readable'; chat: string; with: string; record: Point | null }
  /** "Use the devices the server has now": exactly the heads that were shown. */
  | { what: 'use_devices'; offer: DevicesOffer; message: string | null }
  /** The one tap that carries text, and only between this browser's tabs. Never logged. */
  | { what: 'send'; request: SendRequest }
  /** A reaction, sealed and posted as a send is. Its own name: a tab that does not know it does nothing with it. */
  | { what: 'react'; request: SendRequest }
  /** An unsent message was deleted. */
  | { what: 'drop'; message: string }
  | ChatNote;

/** What a tab only tells the one that does the work; told again until it was heard. */
type ChatNote =
  | { what: 'open_chat'; chat: string; with: string }
  | { what: 'headers'; chat: string; with: string; headers: readonly string[] }
  /** A tab could not open the seal made for this device. */
  | { what: 'bad_seal'; key: string; seal: string }
  /** "Try again": the chats' records are read anew. */
  | { what: 'again' };

const isNote = (tap: Tap): tap is ChatNote =>
  tap.what === 'open_chat' || tap.what === 'headers' || tap.what === 'bad_seal' || tap.what === 'again';

/** What this code can carry out; another tab may run newer code, and gets no answer for the rest. */
const KNOWN_TAPS: Readonly<Record<Tap['what'], true>> = {
  yes: true,
  no: true,
  dismiss: true,
  sign_out: true,
  remove: true,
  history: true,
  start_over: true,
  that_was_me: true,
  use_devices: true,
  again: true,
  turn: true,
  cancel_turn: true,
  write_readable: true,
  send: true,
  react: true,
  drop: true,
  open_chat: true,
  headers: true,
  bad_seal: true,
};

/** Taps about devices and their keys: repair gives way to them. */
const DEVICE_TAPS: ReadonlySet<Tap['what']> = new Set<Tap['what']>([
  'yes',
  'no',
  'history',
  'remove',
  'sign_out',
  'start_over',
  'that_was_me',
]);

/** The tasks that post to a chat: their pauses are by kind and chat, not by task. */
const postsTo = (action: Action): string | null =>
  action.type === 'hand_back_records' || action.type === 'sign_record' ? action.chat : null;

const pauseKey = (task: Task): string => {
  const chat = postsTo(task.do);
  return chat === null ? `task:${task.id}` : `${task.do.type}:${chat}`;
};

/** A time of the server's as this app writes it, or null for what is none. */
function timeOf(text: string | undefined): string | null {
  const at = text === undefined ? NaN : Date.parse(text);
  return Number.isNaN(at) ? null : new Date(at).toISOString();
}

/** The parts of a stored state the engine picks things by. */
interface StoredShape {
  people: AcceptedPeople;
}

type Followed =
  /** `from`: which tab does the work, so that a new one is noticed. */
  | { type: 'snapshot'; snapshot: E2eeSnapshot; from?: string }
  | { type: 'hello' }
  /** A following tab hands a tap to the one that does the work; `request` matches the answer to it. */
  | { type: 'tap'; request: string; tap: Tap; until: number }
  | { type: 'answer'; request: string; answer: TapAnswer | null }
  /** This browser is being signed out and its record deleted: the working tab makes nothing more. */
  | { type: 'halt' };

const b64 = e2ee.bytesToBase64Url;

function bytesOf(text: string): Uint8Array {
  const bytes = e2ee.base64UrlToBytes(text);
  if (bytes === null) throw new TypeError('not base64url');
  return bytes;
}

function uuidBytes(text: string): Uint8Array {
  const bytes = e2ee.uuidToBytes(text);
  if (bytes === null) throw new TypeError('not a uuid');
  return bytes;
}

function uuidText(bytes: Uint8Array): string {
  const text = e2ee.bytesToUuid(bytes);
  if (text === null) throw new TypeError('not a 16-byte id');
  return text;
}

/**
 * Which tasks each one waits for while they are in the list; every other task
 * passes. A new task type has to be entered here and in `runner`.
 */
const WAITS_FOR: Readonly<Record<Action['type'], readonly Action['type'][]>> = {
  // On the way out, in this order
  remove_self: [],
  delete_keys: ['remove_self'],
  end_session: ['remove_self', 'delete_keys'],
  delete_state: ['remove_self', 'delete_keys', 'end_session'],
  // Nothing is sent or read for keys that are about to be replaced
  new_keys: [],
  start_list: ['new_keys'],
  register: ['new_keys', 'start_list'],
  fetch_note: ['new_keys'],
  add_entry: ['new_keys'],
  write_note: ['new_keys'],
  fetch_lists: [],
  fetch_records: [],
  seal_history: [],
  remove_entry: [],
  hand_back_entries: ['new_keys'],
  hand_back_list: ['new_keys'],
  // The server has to know the signer's list before it takes a record of theirs
  hand_back_records: ['new_keys', 'register', 'hand_back_list', 'hand_back_entries'],
  sign_record: ['new_keys', 'register'],
  delete_own_seal: ['new_keys', 'register'],
  tell: [],
};

const NO_ANSWER = { ok: false, status: null, code: null } as const;

/** `next`, with every view that says what it said before kept as the object it was. */
function keptChats(
  before: E2eeSnapshot['chats'] | undefined,
  next: E2eeSnapshot['chats'],
): E2eeSnapshot['chats'] {
  if (!before) return next;
  let same = Object.keys(before).length === Object.keys(next).length;
  const kept: Record<string, ChatView> = {};
  for (const [id, view] of Object.entries(next)) {
    const old = before[id];
    kept[id] = old && JSON.stringify(old) === JSON.stringify(view) ? old : view;
    same &&= kept[id] === old;
  }
  return same ? before : kept;
}

const refusedAnswer = (reply: { status: number | null; code: string | null }): TapAnswer => ({
  type: 'refused',
  status: reply.status,
  code: reply.code,
});

/** The server calls, each given up (as not answered) when `cut` says so. */
function cuttable(api: DeviceApi, cut: () => Promise<void>): DeviceApi {
  const wrapped = {} as Record<string, unknown>;
  for (const [name, send] of Object.entries(api) as [string, (...args: unknown[]) => Promise<unknown>][]) {
    wrapped[name] = (...args: unknown[]) => Promise.race([send(...args), cut().then(() => NO_ANSWER)]);
  }
  return wrapped as unknown as DeviceApi;
}

export class DeviceEngine {
  private readonly deps: EngineDeps;
  private readonly api: DeviceApi;
  /** Resolves when the calls under way are no longer waited for. */
  private cut!: Promise<void>;
  private cutNow!: () => void;
  private history: HistoryMarks = {};
  private readonly user: e2ee.UserId;
  private readonly pauses: readonly number[];

  private state: State | null = null;
  /** The number of the stored state. */
  private saves = 0;
  private keys: DeviceKeys | null = null;
  private stored: StoredDeviceKeys | null = null;
  private oldStored: readonly StoredDeviceKeys[] = [];
  private registered: Registration | null = null;
  private lasting: boolean | null = null;
  private askedToKeep = false;

  /** My lists as the server last gave them, read. */
  private lists: e2ee.DeviceList[] = [];
  private waiting: Waiting[] = [];
  /** The session of each of my devices, as the server last said. */
  private sessionOf = new Map<string, string | null>();
  private needSync = false;
  private others = new Set<string>();
  /** Friends whose lists could not be read; read again when something is new. */
  private unread = new Set<string>();
  private retries = new Map<string, Retry>();
  private commands: (() => Promise<void>)[] = [];
  private refusedSession: string | null = null;
  /** This session was ended by a task: no new keys are made in it. */
  private ending = false;
  private halted = false;
  /** The one look at the clock of this turn. */
  private now = 0;

  // The chat half
  private readonly host: ChatHost;
  private readonly book = new ListBook();
  /** The stored state's text, and the list bytes beside it. */
  private text: string | null = null;
  /** The people of a stored state, and the part of its text they were read from. */
  private parsed: { part: string; people: AcceptedPeople } | null = null;
  private listBytes: ListBytes = {};
  /** Who the other person of a chat is, as a tab said, where the state can't. */
  private withOf = new Map<string, string>();
  /** Chats whose records are to be read; the mark is new with every wish. */
  private wanted = new Map<string, object>();
  private checkedChats = new Set<string>();
  /** Counts the connections of the tab that does the work. */
  private connection = 0;
  /**
   * Open chats and their other person: this tab's own, and in the tab that does the work also
   * those other tabs named.
   */
  private opened = new Map<string, string>();
  /** When the server stored each held record, by chat and the record's bytes. */
  private times = new Map<string, Map<string, string>>();
  /** The most records of each chat that ever passed the check. */
  private longest = new Map<string, number>();
  /** The newest generation the server showed of each person. */
  private served = new Map<string, number>();
  private headerQueue: TabHeader[] = [];
  /** By its bytes, oldest first: headers whose writer's own head is on no list here. In memory only. */
  private heldHeaders = new Map<string, HeadUnknown & { readonly told: TabHeader }>();
  /** Headers already worked through, by chat, person and bytes: told again, one waits for its head. */
  private workedHeaders = new Set<string>();
  /** Headers this tab read and could not check yet, by their bytes: told again to a new leading tab. */
  private ownWaiting = new Map<string, { readonly chat: string; readonly with: string }>();
  /** Seals already counted: several tabs see the same one. */
  private badSeals = new Set<string>();
  private readonly tab = crypto.randomUUID();
  /** The tab whose snapshots this one follows. */
  private leader: string | undefined;
  /** Notes no tab that does the work has heard yet. */
  private unheard = new Map<string, { note: ChatNote }>();
  private sending = new Set<string>();
  private unanswered = false;

  private readonly outbox: Outbox;
  private readonly repair: Repair;
  /** The connection my list was last read on. */
  private listReadOn: string | null = null;
  /** Sends waiting for a chat's records, or for a new connection. */
  private checkWaiters = new Map<string, Set<() => void>>();
  private connectWaiters = new Set<() => void>();
  /** Drafts an earlier leading tab left are dropped once: their text is in other tabs or gone. */
  private droppedDrafts = false;

  private snapshot: E2eeSnapshot = { ...OFF_SNAPSHOT, phase: 'starting' };
  private listeners = new Set<() => void>();
  private channel: BroadcastChannel | null = null;
  /** This tab holds the lock. */
  private leading = false;
  /** Taps sent to the leading tab that it has not answered. */
  private sent = new Map<string, (answer: TapAnswer | null) => void>();
  /** Taps taken from other tabs, so that none is done twice. */
  private taken = new Set<string>();
  private stopping = new AbortController();
  private poked = false;
  private wakeUp: (() => void) | null = null;
  private running: Promise<void> | null = null;

  constructor(deps: EngineDeps) {
    this.deps = deps;
    this.user = uuidBytes(deps.userId) as e2ee.UserId;
    this.pauses = deps.pauses ?? RETRY_PAUSES_MS;
    this.renewCut();
    this.api = boundedApi(cuttable(deps.api, () => this.cut), deps.callTimeout ?? CHAT_CALL_MS);
    this.host = this.chatHost();
    this.outbox = new Outbox(this.outboxHost());
    this.repair = new Repair(this.repairHost());
  }

  private repairHost(): RepairHost {
    return {
      api: this.api,
      page: this.deps.historyBatch ?? HISTORY_BATCH,
      perRead: KEY_REFS_PER_READ,
      pauses: this.pauses,
      connection: () => {
        const on = this.connectionKey();
        if (on === null || on !== this.listReadOn || this.needSync || this.state === null) return null;
        // Older keys a person asked to have sent go first, also while they wait
        return todo(this.state).some((task) => task.do.type === 'seal_history') ? null : on;
      },
      targets: () => this.repairTargets(),
      head: () => {
        const list = this.ownList();
        return list ? b64(list.head.hash) : null;
      },
      seal: async (key, target) => {
        const list = this.ownList();
        if (!this.keys || !list) return null;
        return this.sealFor(key, uuidText(this.keys.sign.deviceId), list, target, mayRepair);
      },
      wake: () => this.wake(),
      reread: () => (this.needSync = true),
    };
  }

  private connectionKey(): string | null {
    const socket = this.deps.socket?.() ?? null;
    const session = this.deps.session();
    return socket === null || session === null ? null : `${session} ${socket}`;
  }

  /** My other active app devices that older keys may go to, on a listed device. */
  private repairTargets(): string[] {
    const state = this.state;
    const list = this.ownList();
    if (state === null || this.keys === null || !list) return [];
    const mine = own(state);
    const head: Head = { generation: list.generation, number: list.head.number, hash: b64(list.head.hash) };
    const devices = new Set((this.newestOwn()?.entries ?? []).map((entry) => entry.device));
    return [...devices].filter(
      (device) =>
        device !== mine.device &&
        !mine.refused.includes(device) &&
        isAppDevice(state, this.deps.userId, device) &&
        mayHandOver(state, head, device),
    );
  }

  private outboxHost(): OutboxHost {
    return {
      userId: this.deps.userId,
      api: this.api,
      book: this.book,
      step: (until, work) => this.command(until, false, work),
      state: () => this.state,
      keys: () => this.keys,
      people: () => this.host.people(),
      change: (event) => this.change(event),
      commit: (make) => this.commit(make),
      refresh: (chat, withUser) => this.refresh(chat, withUser),
      registerAgain: () => {
        this.host.registerAgain();
        this.needSync = true;
      },
      whenChecked: (chat, withUser, ms) => this.whenChecked(chat, withUser, ms),
      hearHeldHeaders: () => this.hearHeldHeaders(),
      reconnected: (ms) => this.nextConnection(ms),
    };
  }

  private whenChecked(chat: string, withUser: string, ms: number): Promise<void> {
    this.openChat(chat, withUser);
    if (this.checkedChats.has(chat)) return Promise.resolve();
    return new Promise((resolve) => {
      const waiters = this.checkWaiters.get(chat) ?? new Set();
      this.checkWaiters.set(chat, waiters);
      const done = () => {
        clearTimeout(timer);
        waiters.delete(done);
        resolve();
      };
      const timer = setTimeout(done, ms);
      waiters.add(done);
    });
  }

  private nextConnection(ms: number): Promise<boolean> {
    return new Promise((resolve) => {
      const done = (yes: boolean) => {
        clearTimeout(timer);
        this.connectWaiters.delete(connected);
        resolve(yes);
      };
      const connected = () => done(true);
      const timer = setTimeout(() => done(false), ms);
      this.connectWaiters.add(connected);
    });
  }

  /** What a refused send asks for, done at once: the send goes on only after it. */
  private async refresh(chat: string, withUser: string): Promise<void> {
    await this.sync();
    await this.readOther(withUser);
    await fetchRecords(this.host, chat);
    for (const task of this.state ? todo(this.state) : []) {
      if (task.do.type === 'hand_back_records' && task.do.chat === chat) await this.runTask(task);
    }
  }

  private chatHost(): ChatHost {
    return {
      userId: this.deps.userId,
      api: this.api,
      book: this.book,
      state: () => this.state,
      keys: () => this.keys,
      people: () => (this.text === null ? {} : this.peopleOf(this.text)),
      change: (event) => this.change(event),
      readPerson: (userId) => (userId === this.deps.userId ? this.sync() : this.readOther(userId)),
      withUser: (chat) => this.withUser(chat),
      stamp: (chat) => {
        const connection = this.connection;
        const wish = this.wanted.get(chat);
        return () => this.connection === connection && this.wanted.get(chat) === wish;
      },
      took: (chat, log, accepted, current) => {
        if (current) {
          this.checkedChats.add(chat);
          for (const done of [...(this.checkWaiters.get(chat) ?? [])]) done();
        }
        // Only a log longer than any before ends the pauses: any other answer can be had at will
        if (accepted > (this.longest.get(chat) ?? 0)) {
          this.longest.set(chat, accepted);
          this.retries.delete(`hand_back_records:${chat}`);
          this.retries.delete(`sign_record:${chat}`);
        }
        this.keepTimes(chat, log.records, log.times);
      },
      registerAgain: () => {
        this.registered = null;
        this.refusedSession = null;
      },
    };
  }

  /** Times are kept for the records held, and only those that are times. */
  private keepTimes(chat: string, records: readonly string[], times: readonly string[] | undefined): void {
    const sent = new Map(records.map((bytes, at) => [bytes, timeOf(times?.[at])]));
    const before = this.times.get(chat);
    const kept = new Map<string, string>();
    for (const record of (this.state && chatOf(this.state, chat)?.records) ?? []) {
      const time = sent.get(record.bytes) ?? before?.get(record.bytes);
      if (time) kept.set(record.bytes, time);
    }
    this.times.set(chat, kept);
  }

  /** Reading the whole state is slow with long lists: not while the text of its people stays. */
  private peopleOf(text: string): AcceptedPeople {
    // All of `people` is between these two; without them the whole text is compared
    const from = text.indexOf('"people":');
    const to = text.indexOf('"chats":', from);
    const part = from >= 0 && to > from ? text.slice(from, to) : text;
    if (this.parsed?.part !== part) {
      this.parsed = { part, people: (JSON.parse(text) as StoredShape).people };
    }
    return this.parsed.people;
  }

  private withUser(chat: string): string | null {
    const held = this.state === null ? '' : (chatOf(this.state, chat)?.with ?? '');
    return held || (this.withOf.get(chat) ?? null);
  }

  private renewCut(): void {
    this.cut = new Promise((resolve) => (this.cutNow = resolve));
  }

  /** A call that hangs must not hold up what a person waits for. */
  private interrupt(): void {
    this.cutNow();
    this.renewCut();
  }

  get userId(): string {
    return this.deps.userId;
  }

  /** Nothing more is made or sent, here or in the tab that does the work. */
  halt(): void {
    this.channel?.postMessage({ type: 'halt' } satisfies Followed);
    this.halted = true;
    this.ending = true;
    this.heldHeaders.clear();
    this.workedHeaders.clear();
    this.ownWaiting.clear();
    this.repair.drop();
    this.interrupt();
    if (this.leading) this.publishAs({ ...OFF_SNAPSHOT, phase: 'stopped', why: 'removed' });
    this.wake();
  }

  getSnapshot = (): E2eeSnapshot => this.snapshot;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  start(): void {
    if (this.running === null) this.running = this.lead().finally(() => this.dropCommands());
  }

  /** Resolves once nothing runs anymore and the lock is free. */
  async stop(): Promise<void> {
    this.stopping.abort();
    this.repair.drop();
    this.wake();
    for (const answer of this.sent.values()) answer(null);
    await this.running;
    this.channel?.close();
    this.channel = null;
  }

  /** Something changed, or the connection is back: read again. */
  nudge(): void {
    this.needSync = true;
    for (const userId of this.unread) this.others.add(userId);
    this.unread.clear();
    this.retries.clear();
    this.refusedSession = null;
    this.wake();
  }

  /** E2EE_LIST_CHANGED for `userId`. */
  listChanged(userId: string): void {
    if (userId !== this.deps.userId) this.others.add(userId);
    this.nudge();
  }

  /**
   * Yes, that is me: `consent` is the one the question was shown for. Null when
   * no tab could take the tap.
   */
  yes(device: string, consent: string, history: boolean): Promise<TapAnswer | null> {
    return this.tap({ what: 'yes', device, consent, history });
  }

  /** No: end that session. */
  no(device: string): Promise<TapAnswer | null> {
    return this.tap({ what: 'no', device });
  }

  /** A notice was shown. */
  dismiss(id: number): Promise<TapAnswer | null> {
    return this.tap({ what: 'dismiss', id });
  }

  /** Turn encryption on or off in a chat. */
  setEncryption(chat: string, withUser: string, on: boolean): Promise<TapAnswer | null> {
    return this.tap({ what: 'turn', chat, with: withUser, on });
  }

  cancelTurn(chat: string, withUser: string): Promise<TapAnswer | null> {
    return this.tap({ what: 'cancel_turn', chat, with: withUser });
  }

  /** See `e2eeWriteReadable`. */
  writeReadable(chat: string, withUser: string, record: Point | null): Promise<TapAnswer | null> {
    return this.tap({ what: 'write_readable', chat, with: withUser, record });
  }

  /** "That was me": this browser was stopped by my own start over elsewhere; it starts afresh. */
  thatWasMe(): Promise<TapAnswer | null> {
    return this.tap({ what: 'that_was_me' });
  }

  openChat(chat: string, withUser: string): void {
    this.remember(chat, withUser);
    this.note({ what: 'open_chat', chat, with: withUser });
  }

  private remember(chat: string, withUser: string): void {
    this.opened.delete(chat);
    this.opened.set(chat, withUser);
    if (this.opened.size > MAX_OPEN_CHATS) this.opened.delete(this.opened.keys().next().value!);
  }

  /** The tab that does the work gets the server's event itself; only it reads. */
  recordsChanged(chat: string): void {
    if (!this.leading) return;
    this.checkedChats.delete(chat);
    this.wanted.set(chat, {});
    this.retries.delete(`records:${chat}`);
    this.wake();
  }

  headers(chat: string, withUser: string, headers: readonly string[], waiting = false): void {
    for (const header of headers) {
      if (!waiting) this.ownWaiting.delete(header);
      else this.ownWaiting.set(header, { chat, with: withUser });
    }
    while (this.ownWaiting.size > MAX_HELD_HEADERS) this.ownWaiting.delete(this.ownWaiting.keys().next().value!);
    if (headers.length > 0) this.note({ what: 'headers', chat, with: withUser, headers });
  }

  badSeal(key: string, seal: string): void {
    this.note({ what: 'bad_seal', key, seal });
  }

  /**
   * A new connection. In the tab that does the work, what was read of chats is read again; another
   * tab only says which chats it has open.
   */
  reconnected(): void {
    if (!this.leading) {
      this.sayOpen();
      return;
    }
    this.connection += 1;
    for (const connected of [...this.connectWaiters]) connected();
    this.recheck();
  }

  /** "Try again": from a following tab too. */
  again(): void {
    if (this.leading) {
      this.recheck();
      return;
    }
    this.sayOpen();
    this.note({ what: 'again' });
  }

  private recheck(): void {
    this.checkedChats.clear();
    for (const chat of this.opened.keys()) {
      this.wanted.set(chat, {});
      this.retries.delete(`records:${chat}`);
    }
    this.nudge();
    this.wake();
  }

  private sayOpen(): void {
    for (const [chat, withUser] of [...this.opened]) {
      this.note({ what: 'open_chat', chat, with: withUser });
    }
    for (const note of this.waitingNotes()) this.note(note);
  }

  private waitingNotes(): ChatNote[] {
    return [...this.ownWaiting].map(([header, of]) => ({ what: 'headers', ...of, headers: [header] }));
  }

  /** The tab is looked at again: tell the leading tab what it has not heard. */
  resume(): void {
    if (this.snapshot.phase !== 'follower') return;
    for (const key of this.unheard.keys()) void this.tell(key);
  }

  private note(note: ChatNote): void {
    if (this.halted || this.stopping.signal.aborted) return;
    if (this.leading) {
      this.takeNote(note);
      return;
    }
    // Kept until it was heard, also while it is not yet known who does the work
    const key = JSON.stringify(note);
    this.unheard.set(key, { note });
    if (this.unheard.size > MAX_UNANSWERED) this.unheard.delete(this.unheard.keys().next().value!);
    if (this.snapshot.phase === 'follower') void this.tell(key);
  }

  private async tell(key: string): Promise<void> {
    const told = this.unheard.get(key);
    if (told === undefined || this.sending.has(key)) return;
    this.sending.add(key);
    const answer = await this.tap(told.note);
    this.sending.delete(key);
    if (this.stopping.signal.aborted || this.leading) return;
    // Heard only when the other tab says it did what was asked
    if (answer?.type !== 'none') {
      this.setUnanswered(true);
      return;
    }
    if (this.unheard.get(key) !== told) {
      // Said again while it was being told
      void this.tell(key);
      return;
    }
    this.unheard.delete(key);
    if (this.unheard.size === 0) this.setUnanswered(false);
  }

  private setUnanswered(unanswered: boolean): void {
    this.unanswered = unanswered;
    if (this.snapshot.phase === 'follower') this.publishAs({ ...this.snapshot, unanswered });
  }

  private takeNote(note: ChatNote): void {
    if (note.what === 'again') {
      this.recheck();
      return;
    }
    if (note.what === 'bad_seal') {
      const seen = `${note.key} ${note.seal}`;
      if (this.badSeals.has(seen)) return;
      this.badSeals.add(seen);
      this.commands.push(async () => {
        // Not looked at: the next report of it is
        if (!(await this.checkBadSeal(note.key, note.seal))) this.badSeals.delete(seen);
      });
    } else if (note.what === 'headers') {
      const { chat, with: withUser } = note;
      for (const header of note.headers) {
        const queued = this.headerQueue.some(
          (item) => item.header === header && item.chat === chat && item.with === withUser,
        );
        if (!queued) this.headerQueue.push({ chat, with: withUser, header });
      }
      for (const dropped of this.headerQueue.splice(0, this.headerQueue.length - MAX_HEADERS)) {
        this.retries.delete(`header:${dropped.header}`);
      }
    } else {
      const held = this.state === null ? '' : (chatOf(this.state, note.chat)?.with ?? '');
      // The screen sees who the chat is held with, and a send answers `other_person`
      if (held !== '' && held !== note.with) {
        logger.warn('[e2ee] a chat was opened with another person than it is held with');
        return;
      }
      this.withOf.set(note.chat, note.with);
      this.remember(note.chat, note.with);
      this.retries.delete(`records:${note.chat}`);
      if (!this.checkedChats.has(note.chat) && !this.wanted.has(note.chat)) {
        this.wanted.set(note.chat, {});
      }
    }
    this.wake();
  }

  /** See `e2eeSignOut`. */
  signOut(choice: SignOutChoice): Promise<TapAnswer | null> {
    return this.tap({ what: 'sign_out', choice });
  }

  remove(devices: readonly string[]): Promise<TapAnswer | null> {
    return this.tap({ what: 'remove', devices });
  }

  sendHistory(device: string): Promise<TapAnswer | null> {
    return this.tap({ what: 'history', device });
  }

  /** Send or edit a message of a DM. */
  send(request: SendRequest): Promise<TapAnswer | null> {
    return this.tap({ what: 'send', request });
  }

  /** Store my set of reactions on a message of a DM. */
  react(request: SendRequest): Promise<TapAnswer | null> {
    return this.tap({ what: 'react', request });
  }

  useServerDevices(offer: DevicesOffer, message: string | null = null): Promise<TapAnswer | null> {
    return this.tap({ what: 'use_devices', offer, message });
  }

  drop(message: string): Promise<TapAnswer | null> {
    return this.tap({ what: 'drop', message });
  }

  startOver(proof: ListProof | null): Promise<TapAnswer | null> {
    return this.tap({ what: 'start_over', proof });
  }

  /**
   * A tap may be started until a little before the asking side gives up, in this
   * tab or another, never later. A removal the server did not take stays
   * wanted, and is tried again by itself.
   */
  private tap(tap: Tap): Promise<TapAnswer | null> {
    const limit =
      this.deps.tapTimeout ??
      (tap.what === 'sign_out'
        ? SIGN_OUT_TAP_MS
        : tap.what === 'remove' || tap.what === 'start_over'
          ? LONG_TAP_MS
          : TAP_TIMEOUT_MS);
    const until = Date.now() + limit - Math.min(limit / 10, 1000);
    return this.snapshot.phase === 'follower'
      ? this.forward(tap, until, limit)
      : this.take(tap, until);
  }

  /** Carry out a tap here. */
  private take(tap: Tap, until: number): Promise<TapAnswer | null> {
    if (isNote(tap)) {
      if (!this.leading) return Promise.resolve(null);
      this.takeNote(tap);
      return Promise.resolve({ type: 'none' });
    }
    // Its steps go into the loop one by one: the loop is not held for the whole send
    if (tap.what === 'send' || tap.what === 'react') {
      return this.leading ? this.outbox.send(tap.request, until) : Promise.resolve(null);
    }
    if (DEVICE_TAPS.has(tap.what)) this.repair.drop();
    const change = (event: Event) => this.change(event, {}, true, until);
    const leaving = tap.what === 'sign_out';
    if (leaving) this.interrupt();
    return this.command(until, leaving, async () => {
      if (tap.what === 'sign_out') return this.leaveOnTap(tap.choice, until);
      if (tap.what === 'remove') return this.removeOnTap(tap.devices, change);
      if (tap.what === 'history') return this.historyOnTap(tap.device, change);
      if (tap.what === 'start_over') return this.startOverOnTap(tap.proof, change);
      if (tap.what === 'no') return this.noOnTap(tap.device, change);
      if (tap.what === 'that_was_me') return change({ type: 'tap_that_was_me' });
      if (tap.what === 'turn' || tap.what === 'cancel_turn' || tap.what === 'write_readable') {
        this.withOf.set(tap.chat, tap.with);
        const to = { chat: tap.chat, with: tap.with };
        // The person asks: not held back by what was tried before
        if (tap.what === 'turn') this.retries.delete(`sign_record:${tap.chat}`);
        if (tap.what === 'turn') return change({ type: 'tap_turn', ...to, on: tap.on });
        if (tap.what === 'cancel_turn') return change({ type: 'tap_cancel_turn', ...to });
        return change({ type: 'tap_write_readable', ...to, record: tap.record });
      }
      if (tap.what === 'use_devices') {
        // The rules refuse it as stale if anything shown has moved on
        return change({ type: 'tap_use_server_devices', ...tap.offer, message: tap.message });
      }
      if (tap.what === 'drop') return change({ type: 'done', message: tap.message });
      if (tap.what === 'dismiss') {
        const task = this.state && todo(this.state).find((item) => item.id === tap.id);
        if (!task || task.do.type !== 'tell') return { type: 'none' };
        return change({ type: 'did', id: tap.id });
      }
      const found = this.waiting.find((item) => item.row.id === tap.device);
      // Only what was shown is said yes to
      if (found === undefined || found.row.consent !== tap.consent) return { type: 'stale' };
      return change({
        type: 'tap_yes',
        device: tap.device,
        consent_for: found.consent,
        history: tap.history,
      });
    });
  }

  /** By chat: the sends this tab handed on that have no answer yet. */
  private handed = new Map<string, number>();

  private forward(tap: Tap, until: number, limit: number): Promise<TapAnswer | null> {
    const channel = this.channel;
    if (channel === null || this.stopping.signal.aborted) return Promise.resolve(null);
    // A send waits its turn behind the chat's others, so its answer may take as long as theirs too
    const chat = tap.what === 'send' || tap.what === 'react' ? tap.request.chat : null;
    const ahead = chat === null ? 0 : (this.handed.get(chat) ?? 0);
    if (chat !== null) this.handed.set(chat, ahead + 1);
    const request = crypto.randomUUID();
    return new Promise((resolve) => {
      const answer = (value: TapAnswer | null) => {
        clearTimeout(timer);
        this.sent.delete(request);
        if (chat !== null) this.handed.set(chat, this.handed.get(chat)! - 1);
        resolve(value);
      };
      const timer = setTimeout(() => answer(null), limit * (ahead + 1));
      this.sent.set(request, answer);
      channel.postMessage({ type: 'tap', request, tap, until } satisfies Followed);
    });
  }

  private async answerTap(request: string, tap: Tap, until: number): Promise<void> {
    if (!Object.prototype.hasOwnProperty.call(KNOWN_TAPS, tap.what) || this.taken.has(request)) return;
    this.taken.add(request);
    const answer = await this.take(tap, until);
    try {
      this.channel?.postMessage({ type: 'answer', request, answer } satisfies Followed);
    } catch {
      // Closed meanwhile: the asking tab's time limit answers it
    }
  }

  /**
   * Run `work` in the loop. Null, with nothing done, if it can't start before `until`; with
   * `bounded`, null from then on even if it is still running.
   */
  private command<T>(until: number, bounded: boolean, work: () => Promise<T>): Promise<T | null> {
    const { phase, why } = this.snapshot;
    // No loop here to take it
    if (this.stopping.signal.aborted || phase === 'follower' || why === 'no_web_locks') {
      return Promise.resolve(null);
    }
    return new Promise((resolve) => {
      // The loop may be held up: the answer does not wait for it
      const timer = setTimeout(() => resolve(null), until - Date.now());
      this.commands.push(async () => {
        if (!bounded) clearTimeout(timer);
        try {
          resolve(this.state === null || Date.now() >= until ? null : await work());
        } catch (error) {
          // The app is not handed the engine's errors
          resolve(null);
          throw error;
        } finally {
          clearTimeout(timer);
        }
      });
      this.wake();
    });
  }

  // What a tap carries out at once, so that its answer says how it went

  private async leaveOnTap(choice: SignOutChoice, until: number): Promise<TapAnswer | null> {
    if (choice === 'keep') return this.change({ type: 'tap_sign_out_keep' }, {}, true, until);
    // The server may be gone or stuck: leaving goes on without it
    const limit = this.deps.signOutServer ?? SIGN_OUT_SERVER_MS;
    const timer = setInterval(() => this.interrupt(), limit);
    try {
      return choice === 'delete'
        ? await this.deleteOnTap(until)
        : await this.askOnTap(choice === 'check', until);
    } finally {
      clearInterval(timer);
    }
  }

  /**
   * Leave only if, by the list the server gives now, another device goes on reading and nothing is
   * left to send to it; the keys go once the server has taken this browser off the list. Without an
   * answer from the server the keys stay.
   */
  private async askOnTap(dry: boolean, until: number): Promise<TapAnswer | null> {
    const unanswered = refusedAnswer(NO_ANSWER);
    for (let round = 0; round < LEAVE_ROUNDS; round++) {
      const read = await this.sync();
      // Read in the same tap: a device signed in nowhere does not go on reading
      const sessions = read ? await this.api.sessions() : null;
      const live = sessions?.ok ? new Set(sessions.value.map((session) => session.id)) : null;
      if (this.state === null) return null;
      const held = this.heldBack(live);
      // Without a fresh list, a question the stored one gives is still asked
      if (held !== null) return { type: held };
      if (!read || live === null) return unanswered;
      if (dry) return { type: 'none' };
      // A device let in here gets its note first: only this one writes it, after its own
      if (noteOwed(this.state)) return unanswered;
      for (const task of todo(this.state).filter((item) => item.do.type === 'write_note')) {
        if ((await this.runTask(task)) !== 'done') return unanswered;
      }
      if (Date.now() >= until) return null;
      const mine = own(this.state);
      if (mine.status === 'listed') {
        const list = this.ownList();
        if (!list || !this.keys) return unanswered;
        // Written on the very list the decision was made on: the server refuses it if that moved on
        const sent = await this.sendRemovals(this.keys, list, [mine.device]);
        if (sent === 'conflict') continue;
        if (sent !== 'sent') return unanswered;
      }
      const answer = await this.change({ type: 'tap_sign_out_delete' }, {}, true, until);
      if (answer === null) return null;
      const removal = this.leavingTask('remove_self');
      if (removal) await this.change({ type: 'did', id: removal.id });
      await this.deleteMyKeys();
      return this.finishLeaving();
    }
    return unanswered;
  }

  /** The person chose it: the keys go first, then the server is told as far as it can be. */
  private async deleteOnTap(until: number): Promise<TapAnswer | null> {
    const keys = this.keys;
    const answer = await this.change({ type: 'tap_sign_out_delete' }, {}, true, until);
    if (answer === null) return null;
    await this.deleteMyKeys();
    if (this.stored !== null) return null;
    const removal = this.leavingTask('remove_self');
    if (removal && keys) {
      // Still good in memory for signing this one entry
      const told = await this.removeEntries([own(this.state!).device], keys).catch((): Outcome => 'retry');
      await this.change(
        told === 'handled'
          ? { type: 'did', id: removal.id }
          : { type: 'failed', id: removal.id, why: 'unreachable' },
      );
    }
    return this.finishLeaving();
  }

  /** Why signing out here has to be asked about first, by the state as it stands. */
  private heldBack(live: ReadonlySet<string> | null): 'last_device' | 'sending_history' | null {
    const state = this.state!;
    const mine = own(state);
    // Stopped: nothing says another device can read what this one can
    if (mine.status === 'stopped') return 'last_device';
    if (mine.status !== 'listed') return null;
    const apps = new Set<string>();
    for (const entry of this.newestOwn()?.entries ?? []) {
      if (entry.kind === 'remove') apps.delete(entry.device);
      else if (entry.role === 'app') apps.add(entry.device);
    }
    apps.delete(mine.device);
    for (const removing of mine.removing) apps.delete(removing.device);
    for (const device of live ? apps : []) {
      const session = this.sessionOf.get(device);
      if (!session || !live!.has(session)) apps.delete(device);
    }
    if (apps.size === 0) return 'last_device';
    const sending =
      todo(state).some((task) => task.do.type === 'seal_history') || Object.values(mine.adding).includes(true);
    return sending ? 'sending_history' : null;
  }

  private leavingTask(type: Action['type']): Task | undefined {
    return this.state === null ? undefined : todo(this.state).find((item) => item.do.type === type);
  }

  private async deleteMyKeys(): Promise<void> {
    const task = this.leavingTask('delete_keys');
    if (task) await this.deleteKeys(task.id);
  }

  private async finishLeaving(): Promise<TapAnswer> {
    // The sign-out that follows ends this session; the engine does not start anew meanwhile
    this.ending = true;
    const session = this.leavingTask('end_session');
    if (session) await this.change({ type: 'did', id: session.id });
    if (this.leavingTask('delete_state')) await this.deleteState();
    return { type: 'done' };
  }

  /**
   * The No is stored first, so that the device is taken off the list whenever a list names it.
   * The list is read after that, and says what there is to tell: taken off it now, still on it,
   * or (`unlisted`) never named on it.
   */
  private async noOnTap(
    device: string,
    change: (event: Event) => Promise<Answer | null>,
  ): Promise<TapAnswer | null> {
    const answer = await change({ type: 'tap_no', device });
    if (answer === null) return null;
    const read = await this.sync();
    if (this.state === null) return null;
    if (this.onList(device)) {
      const removed = await this.removeOnTap([device], change);
      // The answer of a no that was taken
      return removed?.type === 'done' ? { type: 'none' } : removed;
    }
    const named = this.newestOwn()?.entries.some((entry) => entry.device === device) ?? false;
    return read && !named ? { type: 'unlisted' } : answer;
  }

  private onList(device: string): boolean {
    const entry = this.newestOwn()?.entries.filter((item) => item.device === device).pop();
    return entry !== undefined && entry.kind !== 'remove';
  }

  private async removeOnTap(
    devices: readonly string[],
    change: (event: Event) => Promise<Answer | null>,
  ): Promise<TapAnswer | null> {
    let sessionOnly = false;
    for (const device of devices) {
      const answer = await change({ type: 'tap_remove', device });
      if (answer === null) return null;
      if (answer.type === 'session_only') sessionOnly = true;
    }
    this.retries.clear();
    const wanted = (type: Action['type']) =>
      todo(this.state!).filter(
        (item) => item.do.type === type && 'device' in item.do && devices.includes(item.do.device),
      );
    // Only a listed device can write a removal the others take
    const listed = own(this.state!).status === 'listed';
    // Off the list first, then the sessions
    const removals = listed ? wanted('remove_entry') : [];
    if (removals.length > 0) {
      const outcome = await this.runTask(removals[0]);
      if (outcome !== 'handled') return refusedAnswer(NO_ANSWER);
    }
    for (const task of this.state ? wanted('end_session') : []) {
      if ((await this.runTask(task)) !== 'done') return refusedAnswer(NO_ANSWER);
    }
    const stays =
      (!listed || sessionOnly) &&
      (this.newestOwn()?.entries ?? []).some((entry) => devices.includes(entry.device));
    return stays ? { type: 'session_only' } : { type: 'done' };
  }

  private async historyOnTap(
    device: string,
    change: (event: Event) => Promise<Answer | null>,
  ): Promise<TapAnswer | null> {
    const answer = await change({ type: 'tap_send_history', device });
    // Pressed again: one that waits is tried now
    this.retries.clear();
    return answer;
  }

  private async startOverOnTap(
    proof: ListProof | null,
    change: (event: Event) => Promise<Answer | null>,
  ): Promise<TapAnswer | null> {
    const me = await this.api.me();
    if (!me.ok) return refusedAnswer(me);
    // Decided on what the server has now: a yes may have come meanwhile
    this.needSync = false;
    await this.readMe(me.value);
    await this.cancelStart();
    if (this.state === null) return null;
    if (own(this.state).status === 'listed') return { type: 'stale' };
    const answer = await change({
      type: 'tap_start_over',
      proven: proof !== null,
      sealed: me.value.sealed,
      now: me.value.now,
      clock: Math.floor(Date.now() / 1000),
    });
    if (answer === null || answer.type !== 'none' || proof === null) return answer;
    const keys = todo(this.state!).find((item) => item.do.type === 'new_keys');
    if (keys) await this.runTask(keys);
    const start = this.state && todo(this.state).find((item) => item.do.type === 'start_list' && item.do.proof);
    if (!start || start.do.type !== 'start_list' || !this.keys) return refusedAnswer(NO_ANSWER);
    const entry = await writeFirstEntry(this.keys.sign, this.user, start.do.generation, this.keys.seal.public);
    // The proof is sent once and kept nowhere
    const reply = await this.api.createList(b64(entry), proof);
    this.needSync = true;
    // No answer says nothing either way: the server's list decides
    const read = await this.sync();
    if (reply.ok || (read && this.state && own(this.state).status === 'listed')) return { type: 'done' };
    return refusedAnswer(reply);
  }

  /** A start over lives only as long as its tap. To be called right after my lists were read. */
  private async cancelStart(): Promise<boolean> {
    if (this.state === null || own(this.state).starting === null) return false;
    await this.change({ type: 'cancel_start_over' });
    return true;
  }

  private wake(): void {
    this.poked = true;
    this.wakeUp?.();
  }

  // One writer

  private async lead(): Promise<void> {
    const { locks, userId } = this.deps;
    if (locks === null) {
      // Without a lock two tabs could both send; nothing is made or sent.
      this.publishAs({ ...OFF_SNAPSHOT, phase: 'stopped', why: 'no_web_locks' });
      return;
    }
    const name = `semaphore-e2ee:${userId}`;
    this.openChannel();
    const lead = async () => {
      this.leading = true;
      this.unanswered = false;
      this.publishAs({ ...OFF_SNAPSHOT, phase: 'starting' });
      for (const { note } of this.unheard.values()) this.takeNote(note);
      this.unheard.clear();
      for (const note of this.waitingNotes()) this.takeNote(note);
      // A copy: each one is remembered anew, at the end
      for (const [chat, withUser] of [...this.opened]) this.takeNote({ what: 'open_chat', chat, with: withUser });
      await this.loop();
    };
    try {
      const got = await locks.request(name, { ifAvailable: true }, async (lock) => {
        if (lock === null) return false;
        await lead();
        return true;
      });
      if (got || this.stopping.signal.aborted) return;
      this.publishAs({ ...OFF_SNAPSHOT, phase: 'follower' });
      this.channel?.postMessage({ type: 'hello' } satisfies Followed);
      for (const key of this.unheard.keys()) void this.tell(key);
      await locks.request(name, { signal: this.stopping.signal }, lead);
    } catch (error) {
      if (!this.stopping.signal.aborted) {
        logger.error('[e2ee] could not take the lock', (error as Error)?.name);
        // As without Web Locks: nothing is made or sent
        this.publishAs({ ...OFF_SNAPSHOT, phase: 'stopped', why: 'no_web_locks' });
      }
    }
  }

  private openChannel(): void {
    try {
      this.channel = this.deps.channel?.() ?? null;
    } catch (error) {
      // Other tabs are then told nothing
      logger.warn('[e2ee] no channel between tabs', (error as Error)?.name);
    }
    if (this.channel === null) return;
    this.channel.onmessage = (event: MessageEvent<Followed>) => {
      const following = this.snapshot.phase === 'follower';
      if (event.data.type === 'snapshot' && following) {
        this.publishAs({
          ...OFF_SNAPSHOT,
          phase: 'follower',
          // Filled in for a tab of older code, which may not send every part
          leader: { ...OFF_SNAPSHOT, ...event.data.snapshot },
          unanswered: this.unanswered,
        });
        if (event.data.from !== this.leader) {
          this.leader = event.data.from;
          this.sayOpen();
        }
        // It speaks: tell it what it has not heard
        if (this.unanswered) this.resume();
      } else if (event.data.type === 'hello' && !following) {
        this.channel?.postMessage({
          type: 'snapshot',
          snapshot: this.snapshot,
          from: this.tab,
        } satisfies Followed);
      } else if (event.data.type === 'tap' && this.leading) {
        const { request, tap, until } = event.data;
        void this.answerTap(request, tap, until).catch(() => {});
      } else if (event.data.type === 'answer') {
        this.sent.get(event.data.request)?.(event.data.answer);
      } else if (event.data.type === 'halt' && this.leading) {
        this.halt();
      }
    };
  }

  private publishAs(next: E2eeSnapshot): void {
    if (JSON.stringify(next) === JSON.stringify(this.snapshot)) return;
    // What did not change stays the same object, so that screens reading it are not drawn again
    const leader = next.leader && {
      ...next.leader,
      chats: keptChats(this.snapshot.leader?.chats, next.leader.chats),
    };
    const snapshot = { ...next, chats: keptChats(this.snapshot.chats, next.chats), leader };
    this.snapshot = snapshot;
    if (snapshot.phase !== 'follower') {
      this.channel?.postMessage({ type: 'snapshot', snapshot, from: this.tab } satisfies Followed);
    }
    for (const listener of this.listeners) listener();
  }

  // The loop

  private async loop(): Promise<void> {
    const stopped = this.stopping.signal;
    while (!stopped.aborted) {
      try {
        const passed = await this.turn();
        this.publish();
        // Only now: what throws again and again has to reach the end of its pauses
        if (passed) this.retries.delete('open');
      } catch (error) {
        // Start again from what is stored
        logger.error('[e2ee] the engine stumbled', (error as Error)?.name);
        this.state = null;
        this.fail('open');
      }
    }
  }

  /** Taps nothing will take anymore are answered with null. */
  private async dropCommands(): Promise<void> {
    this.state = null;
    this.heldHeaders.clear();
    this.workedHeaders.clear();
    this.ownWaiting.clear();
    for (const command of this.commands.splice(0)) await command().catch(() => {});
  }

  /** One piece of work. True when a task or an idle turn has passed. */
  private async turn(): Promise<boolean> {
    this.now = Date.now();
    // After a stumble the store is read again before anything else, a tap too
    if (this.state === null && !this.halted) {
      if (this.due('open')) {
        await this.open();
        return false;
      }
      if (this.retries.get('open')!.due !== Infinity) {
        await this.idle();
        return false;
      }
    }
    const command = this.commands.shift();
    if (command) {
      await command();
      return false;
    }
    if (this.halted) {
      await this.idle();
      return false;
    }
    if (this.state === null) {
      await this.open();
      return false;
    }
    const status = own(this.state).status;
    if (this.needSync && status !== 'removed') {
      if (this.due('sync')) await this.sync();
      else await this.idle();
      return false;
    }
    // Still under way after the lists were read: the server did not take it
    if (await this.cancelStart()) return false;
    const other = this.others.values().next().value;
    if (other !== undefined) {
      this.others.delete(other);
      if (person(this.state, other) !== null) await this.readOther(other);
      return false;
    }
    if (await this.registerAfterSignIn()) return false;
    for (const chat of this.wanted.keys()) {
      if (!this.due(`records:${chat}`)) continue;
      await this.readChat(chat);
      return false;
    }
    const header = this.headerQueue.find((item) => this.due(`header:${item.header}`));
    if (header !== undefined) {
      await this.readHeaderBytes(header);
      return false;
    }
    const task = this.nextTask();
    if (task) await this.runTask(task);
    else if (!(await this.repair.step(this.now))) await this.idle();
    return true;
  }

  private async readChat(chat: string): Promise<void> {
    const wish = this.wanted.get(chat);
    const key = `records:${chat}`;
    let outcome: Outcome;
    try {
      outcome = this.withUser(chat) === null ? 'wait' : await fetchRecords(this.host, chat);
    } catch (error) {
      this.fail(key);
      throw error;
    }
    if (outcome === 'retry') {
      this.fail(key);
    } else if (this.wanted.get(chat) === wish) {
      // Unless it changed again while it was read
      this.wanted.delete(chat);
      this.retries.delete(key);
    }
  }

  /** One without an answer waits by itself; the others go on. */
  private async readHeaderBytes(header: TabHeader): Promise<void> {
    const key = `header:${header.header}`;
    const worked = `${header.chat} ${header.with} ${header.header}`;
    // Nothing new to say of it while its writer's head is on no list here
    const named = this.workedHeaders.has(worked) ? await namedHead(header.header) : null;
    if (!this.workedHeaders.has(worked) || (named !== null && this.headListed(named))) {
      const taken = await takeHeader(this.host, header);
      if (taken === 'retry') {
        this.fail(key);
        return;
      }
      if (typeof taken === 'object') this.holdHeader(header, taken);
      else this.heldHeaders.delete(header.header);
      this.workedHeaders.add(worked);
    }
    const at = this.headerQueue.indexOf(header);
    if (at >= 0) this.headerQueue.splice(at, 1);
    this.retries.delete(key);
  }

  /** Whether an accepted list of the writer has the head: a look at the state, nothing is checked. */
  private headListed({ writer, head }: HeadUnknown): boolean {
    if (this.text === null) return false;
    return (this.peopleOf(this.text)[writer]?.lists ?? []).some(
      (list) => list.generation === head.generation && list.entries[head.number - 1]?.hash === head.hash,
    );
  }

  private holdHeader(told: TabHeader, unknown: HeadUnknown): void {
    this.heldHeaders.set(told.header, { ...unknown, told });
    if (this.heldHeaders.size > MAX_HELD_HEADERS) this.heldHeaders.delete(this.heldHeaders.keys().next().value!);
  }

  /**
   * Give held headers (all, or of one writer) to the rules again: one whose writer's head the lists now have counts whole,
   * the heads it names for the other person too, and is done. The others are not looked at further.
   */
  private async hearHeldHeaders(of?: string): Promise<void> {
    for (const [header, held] of [...this.heldHeaders]) {
      if ((of !== undefined && held.writer !== of) || !this.headListed(held)) continue;
      const taken = await takeHeader(this.host, held.told, true);
      if (taken === 'done' || taken === 'refused') this.heldHeaders.delete(header);
    }
  }

  private due(key: string): boolean {
    return (this.retries.get(key)?.due ?? 0) <= this.now;
  }

  private fail(key: string): void {
    const attempts = (this.retries.get(key)?.attempts ?? 0) + 1;
    const due = attempts > this.pauses.length ? Infinity : Date.now() + this.pauses[attempts - 1];
    this.retries.set(key, { attempts, due });
  }

  /** Until something new, or until the next retry is due. */
  private async idle(): Promise<void> {
    if (this.poked) {
      this.poked = false;
      return;
    }
    // The same look at the clock as `due`, so no retry falls between the two
    const now = this.now;
    const next = Math.min(
      ...[...[...this.retries.values()].map((retry) => retry.due), this.repair.resumes()].filter(
        (due) => due > now,
      ),
    );
    let timer: ReturnType<typeof setTimeout> | undefined;
    await new Promise<void>((resolve) => {
      this.wakeUp = resolve;
      if (Number.isFinite(next)) timer = setTimeout(resolve, Math.min(next - now, MAX_TIMER_MS));
    });
    clearTimeout(timer);
    this.wakeUp = null;
    this.poked = false;
  }

  // The store

  private async adopt(loaded: Extract<Loaded, { kind: 'ok' }>): Promise<void> {
    await this.book.addStored(loaded.record.lists ?? {});
    this.text = loaded.record.state;
    this.listBytes = loaded.record.lists ?? {};
    this.state = loaded.state;
    this.saves = loaded.record.saves;
    this.keys = loaded.keys;
    this.stored = loaded.record.keys;
    this.oldStored = loaded.record.oldKeys;
    this.registered = loaded.record.registered;
    this.lasting = loaded.record.lasting;
    this.history = loaded.record.history ?? {};
  }

  private async reload(): Promise<boolean> {
    const loaded = await this.deps.store.load(this.deps.userId);
    if (loaded.kind !== 'ok') return false;
    await this.adopt(loaded);
    return true;
  }

  private async open(): Promise<void> {
    if (!this.due('open')) return this.idle();
    const loaded = await this.deps.store.load(this.deps.userId);
    if (loaded.kind === 'none') {
      await this.create();
      return;
    }
    if (loaded.kind !== 'ok') {
      this.publishAs({ ...OFF_SNAPSHOT, phase: 'unreadable', why: loaded.kind });
      // A failed read is tried again; what was read and is bad stays bad
      if (loaded.kind === 'unreadable') this.fail('open');
      else this.retries.set('open', { attempts: 1, due: Infinity });
      return;
    }
    await this.adopt(loaded);
    this.needSync = true;
    if (!this.droppedDrafts) {
      for (const message of drafts(this.state!)) await this.change({ type: 'done', message });
      this.droppedDrafts = true;
    }
    this.keepStorage();
  }

  /** New keys for a browser that has nothing. */
  private async create(): Promise<void> {
    const made = await generateDeviceKeys();
    const device = uuidText(made.keys.sign.deviceId);
    const seal = b64(made.keys.seal.public);
    this.state = newState(this.deps.userId, device, seal);
    // Not applied again on another state: that would replace the keys stored there
    const answer = await this.change(
      { type: 'keys', device, seal },
      { keys: made.stored, oldKeys: [], registered: null },
      false,
    );
    if (answer === null) return;
    // What was just stored, without a read that could fail
    this.keys = made.keys;
    this.stored = made.stored;
    this.oldStored = [];
    this.registered = null;
    this.needSync = true;
    this.keepStorage();
  }

  /**
   * Ask the browser to keep the storage, unless it has answered before. Nothing
   * waits for it: the browser may ask the person, who may never answer.
   */
  private keepStorage(): void {
    const { persist, store, userId } = this.deps;
    if (persist === undefined || this.lasting !== null || this.askedToKeep) return;
    this.askedToKeep = true;
    persist().then(
      (lasting) => {
        if (lasting === null || this.stopping.signal.aborted) return;
        this.commands.push(async () => {
          this.lasting = lasting;
          await store.patch(userId, { lasting });
        });
        this.wake();
      },
      (error: unknown) => logger.warn('[e2ee] could not ask to keep the storage', (error as Error)?.name),
    );
  }

  /**
   * Apply an event and store the result, with what else belongs to it. When
   * something else wrote meanwhile, load again and apply the event again.
   * Nothing is written from `until` on.
   */
  private async change(
    event: Event,
    patch: RecordPatch = {},
    again = true,
    until = Infinity,
  ): Promise<Answer | null> {
    return this.commit((state) => apply(state, event), patch, again, until);
  }

  /** `change` for anything of the rules that gives a state to be saved. */
  private async commit<T>(
    make: (state: State) => Unsaved<T>,
    patch: RecordPatch = {},
    again = true,
    until = Infinity,
  ): Promise<T | null> {
    for (let round = 0; round < 3; round++) {
      if (this.state === null || Date.now() >= until) return null;
      let unsaved = make(this.state);
      this.state = null;
      for (let attempt = 0; ; attempt++) {
        const result = await unsaved.save(async (text, number, stored) => {
          // The accepted lists' bytes go with the state that accepted them
          const lists = this.book.bytes(this.peopleOf(text));
          const moved = !sameLists(lists, this.listBytes);
          await this.deps.store.put(
            this.deps.userId,
            text,
            number,
            stored,
            moved ? { ...patch, lists } : patch,
          );
          this.saves = number;
          this.text = text;
          this.listBytes = lists;
        });
        if (result.ok) {
          this.state = result.state;
          return result.value;
        }
        if (result.error instanceof StaleStateError) break;
        if (attempt >= 2) throw result.error;
        await new Promise((resolve) => setTimeout(resolve, this.pauses[attempt] ?? 0));
        if (Date.now() >= until) return null;
        unsaved = result.unsaved;
      }
      if (!again || !(await this.reload())) return null;
    }
    throw new Error('the stored state keeps changing');
  }

  /**
   * A tab's report of a seal it could not open is only a hint: the key is read here, and counted if the server's
   * seal for this device is those very bytes and does not open. False if it could not be looked at.
   */
  private async checkBadSeal(ref: string, seal: string): Promise<boolean> {
    const keys = this.keys;
    if (keys === null || this.state === null) return false;
    const reply = await this.api.keys([ref]);
    if (!reply.ok) return false;
    const key = reply.value.find((row) => row.ref === ref);
    const me = uuidText(keys.sign.deviceId);
    if (key?.seals.find((one) => one.device === me)?.sealed !== seal) return true;
    const bytes = e2ee.base64UrlToBytes(key.header);
    const sealed = e2ee.base64UrlToBytes(seal);
    if (!bytes || !sealed) return true;
    const header = await e2ee.readHeaderOuter(bytes);
    if ('outcome' in header || b64(header.keyRef) !== ref) return true;
    const opened = await openSeal(sealed, header, keys.sign.deviceId, keys.seal);
    if (!('outcome' in opened) || opened.outcome === 'tooNew') return true;
    await this.change({ type: 'bad_seal', key: ref });
    return true;
  }

  // Reading the server

  private async readLists(
    userId: string,
    dtos: readonly { generation: number; entries: string }[],
  ): Promise<{ lists: e2ee.DeviceList[] } | { tooNew: boolean }> {
    const user = uuidBytes(userId) as e2ee.UserId;
    const newest = Math.max(0, ...dtos.map((dto) => dto.generation));
    this.served.set(userId, newest);
    const lists: e2ee.DeviceList[] = [];
    for (const dto of dtos) {
      let read: Awaited<ReturnType<typeof e2ee.readList>> | null = null;
      try {
        const bytes = e2ee.base64UrlToBytes(dto.entries);
        if (bytes !== null) read = await e2ee.readList(user, bytes);
      } catch {
        // What throws is as damaged as what the reader refuses
      }
      if (read !== null && !('outcome' in read)) {
        lists.push(read);
        continue;
      }
      logger.warn('[e2ee] a device list was refused', read?.outcome ?? 'damaged', read?.reason ?? '');
      // A bad newest list says nothing about the older ones: keep what is here
      if (dto.generation === newest) return { tooNew: read?.outcome === 'tooNew' };
    }
    this.book.add(userId, lists);
    return { lists };
  }

  /** Read my lists and devices, and let the rules decide. */
  private async sync(): Promise<boolean> {
    this.needSync = false;
    const on = this.connectionKey();
    const reply = await this.api.me();
    if (!reply.ok) {
      this.needSync = true;
      this.fail('sync');
      return false;
    }
    await this.readMe(reply.value);
    this.listReadOn = on;
    return true;
  }

  private async readMe(me: EeMeResponseDto): Promise<void> {
    const read = await this.readLists(this.deps.userId, me.lists);
    if ('tooNew' in read) {
      this.lists = [];
      this.waiting = [];
      this.sessionOf.clear();
      await this.change({ type: 'bad_list', user: this.deps.userId, too_new: read.tooNew });
    } else {
      this.lists = read.lists;
      this.sessionOf = new Map(me.devices.map((row) => [row.id, row.sessionId]));
      const facts = await Promise.all(read.lists.map(listFactOf));
      await this.change({
        type: 'lists',
        user: this.deps.userId,
        lists: facts,
        now: me.now,
        clock: Math.floor(Date.now() / 1000),
      });
      await this.readWaiting(me.devices);
      await this.hearHeldHeaders(this.deps.userId);
    }
    this.retries.delete('sync');
  }

  private async readOther(userId: string): Promise<boolean> {
    const reply = await this.api.lists(userId);
    if (!reply.ok) {
      // The next event or reconnect reads again
      this.unread.add(userId);
      return false;
    }
    const read = await this.readLists(userId, reply.value);
    if ('tooNew' in read) {
      await this.change({ type: 'bad_list', user: userId, too_new: read.tooNew });
    } else {
      const clock = Math.floor(Date.now() / 1000);
      const facts = await Promise.all(read.lists.map(listFactOf));
      await this.change({ type: 'lists', user: userId, lists: facts, now: clock, clock });
      await this.hearHeldHeaders(userId);
    }
    return true;
  }

  /** Of the server's lists, the one the rules go by. */
  private ownList(): e2ee.DeviceList | undefined {
    const newest = this.newestOwn();
    const last = newest?.entries[newest.entries.length - 1];
    if (!newest || !last) return undefined;
    return this.lists.find(
      (list) =>
        list.generation === newest.generation &&
        list.head.number === newest.entries.length &&
        b64(list.head.hash) === last.hash,
    );
  }

  private newestOwn(): List | null {
    if (this.state === null) return null;
    const lists = person(this.state, this.deps.userId)?.lists;
    return lists?.[lists.length - 1] ?? null;
  }

  private async consentOf(row: EeDeviceDto, list: e2ee.DeviceList): Promise<ConsentFact | null> {
    try {
      return await this.readConsent(row, list);
    } catch {
      // A row that can't be read is left out
      return null;
    }
  }

  private async readConsent(row: EeDeviceDto, list: e2ee.DeviceList): Promise<ConsentFact | null> {
    if (row.consent === null) return null;
    const sign = e2ee.checkSignKey(bytesOf(row.signKey));
    const seal = e2ee.checkSealKey(bytesOf(row.sealKey));
    if (!sign.ok || !seal.ok) return null;
    const fact = await consentFactOf(list, 'app', sign.key, seal.key, bytesOf(row.consent));
    // The row's id has to be the one the keys give
    return fact && uuidText(await e2ee.deviceId(sign.key)) === row.id ? fact : null;
  }

  /** The devices waiting for a tap, of sessions still signed in. */
  private async readWaiting(devices: readonly EeDeviceDto[]): Promise<void> {
    const list = this.ownList();
    let rows = devices.filter((row) => row.status === 'waiting');
    if (rows.length > 0) {
      const sessions = await this.api.sessions();
      if (sessions.ok) {
        const live = new Set(sessions.value.map((session) => session.id));
        rows = rows.filter((row) => row.sessionId !== null && live.has(row.sessionId));
      }
    }
    const waiting: Waiting[] = [];
    for (const row of list ? rows : []) {
      const consent = await this.consentOf(row, list!);
      if (consent) waiting.push({ row, consent });
    }
    this.waiting = waiting;
  }

  // Tasks

  /**
   * What carries a task out, or null for one that stays in the list: notices,
   * which the person dismisses, and what needs a proof.
   */
  private runner(task: Task): (() => Promise<Outcome>) | null {
    const action: Action = task.do;
    switch (action.type) {
      case 'fetch_lists':
        return async () => {
          const read =
            action.user === this.deps.userId ? this.sync() : this.readOther(action.user);
          return (await read) ? 'handled' : 'retry';
        };
      case 'register':
        return () => this.register(action.identity);
      case 'start_list':
        // With a proof: starting over, a later part
        return action.proof ? null : () => this.startList(action.generation);
      case 'new_keys':
        return () => this.newKeys(action.keep_old);
      case 'fetch_note':
        return () => this.fetchNote();
      case 'add_entry':
        return () => this.addEntry(action.device);
      case 'write_note':
        return () => this.writeNote(action.device);
      case 'end_session':
        return () => this.endSession(action.device);
      case 'delete_keys':
        return () => this.deleteKeys(task.id);
      case 'delete_state':
        return () => this.deleteState();
      case 'seal_history':
        return () => this.sealHistory(task.id, action.device);
      case 'remove_self':
        return async () => {
          const told = await this.removeEntries([own(this.state!).device]);
          return told === 'handled' ? 'done' : told;
        };
      case 'remove_entry':
        // All of them in one request
        return () =>
          this.removeEntries(
            todo(this.state!).flatMap((item) => (item.do.type === 'remove_entry' ? [item.do.device] : [])),
          );
      case 'fetch_records':
        return () => fetchRecords(this.host, action.chat);
      case 'hand_back_entries':
        // The server takes entries for a person's newest generation only
        return action.head.generation < (this.served.get(action.user) ?? 0)
          ? null
          : () => handBackEntries(this.host, action);
      case 'hand_back_list':
        // With a proof: it needs a tap, which a later part has
        return action.proof ? null : () => handBackList(this.host, action);
      case 'hand_back_records':
        return () => handBackRecords(this.host, action);
      case 'sign_record':
        return () => signRecord(this.host, action);
      case 'delete_own_seal':
        return () => deleteOwnSeal(this.host, action);
      case 'tell':
        return null;
      default: {
        const never: never = action;
        return never;
      }
    }
  }

  /** The first task that can be done now and waits for no other one. */
  private nextTask(): Task | null {
    const tasks = todo(this.state!).filter((task) => this.runner(task) !== null);
    const found = tasks.find(
      (task) =>
        this.due(pauseKey(task)) &&
        !tasks.some(
          (other) =>
            (WAITS_FOR[task.do.type].includes(other.do.type) && this.holdsUp(other, task)) ||
            // A removed device is off the list before its session ends
            (task.do.type === 'end_session' &&
              other.do.type === 'remove_entry' &&
              other.do.device === task.do.device),
        ),
    );
    return found ?? null;
  }

  /**
   * A chat's records wait only for what is about its two people, and not for what rests: the
   * server's refusal of an unknown signer is then the rules' to answer.
   */
  private holdsUp(other: Task, task: Task): boolean {
    if (task.do.type !== 'hand_back_records') return true;
    if (other.do.type !== 'hand_back_entries' && other.do.type !== 'hand_back_list') return true;
    if (this.retries.get(pauseKey(other))?.due === Infinity) return false;
    return (
      other.do.type === 'hand_back_list' ||
      other.do.user === this.deps.userId ||
      other.do.user === this.withUser(task.do.chat)
    );
  }

  private async runTask(task: Task): Promise<Outcome> {
    const key = pauseKey(task);
    const chat = postsTo(task.do);
    const longest = chat === null ? undefined : this.longest.get(chat);
    let outcome: Outcome;
    try {
      outcome = await this.runner(task)!();
    } catch (error) {
      // Counted for the task, so that it can't throw without pauses
      this.fail(key);
      throw error;
    }
    if (this.state === null) return outcome;
    if (chat !== null && outcome !== 'wait') {
      // Every post counts towards a pause, unless the log got longer
      if (this.longest.get(chat) === longest) this.fail(key);
      else this.retries.delete(key);
      if (outcome === 'done') await this.change({ type: 'did', id: task.id });
      if (typeof outcome === 'object') {
        logger.warn('[e2ee] a task was refused', task.do.type, outcome.failed);
        await this.change({ type: 'failed', id: task.id, why: outcome.failed });
      }
    } else if (outcome === 'done') {
      await this.change({ type: 'did', id: task.id });
      this.retries.delete(key);
    } else if (outcome === 'more') {
      this.retries.delete(key);
    } else if (outcome === 'wait') {
      this.retries.set(key, { attempts: 0, due: Infinity });
    } else if (typeof outcome === 'object') {
      logger.warn('[e2ee] a task was refused', task.do.type, outcome.failed);
      await this.change({ type: 'failed', id: task.id, why: outcome.failed });
      this.retries.delete(key);
    } else if (todo(this.state).some((item) => item.id === task.id)) {
      // Still there: not at once again
      this.fail(key);
    }
    return outcome;
  }

  private async register(identity: string | null): Promise<Outcome> {
    const session = this.deps.session();
    const keys = this.keys;
    if (session === null || keys === null) return 'retry';
    const device = own(this.state!).device;
    const last = this.registered;
    // Done as the first step of starting a list
    if (identity === null && last?.session === session && last.device === device) return 'done';

    let consent: string | undefined;
    if (identity !== null) {
      const list = this.lists.find((item) => b64(item.entries[0].hash) === identity);
      if (!list) {
        this.needSync = true;
        return 'retry';
      }
      consent = b64(
        await signConsent(keys.sign, this.user, list.identity, 1, keys.seal.public),
      );
    }
    const proof = await signSession(keys.sign, this.user, session, 1, keys.seal.public);
    if (!proof.ok) return { failed: proof.error };
    const reply = await this.api.register({
      signKey: b64(keys.sign.public),
      sealKey: b64(keys.seal.public),
      proof: b64(proof.value),
      ...(consent === undefined ? {} : { consent }),
    });
    if (!reply.ok) return refusal(reply);
    this.registered = { session, device, identity };
    await this.deps.store.patch(this.deps.userId, { registered: this.registered });
    return 'done';
  }

  /**
   * A listed device in a new session registers again, so the server knows which
   * session is its own. Waiting and starting devices get the task from the rules.
   */
  private async registerAfterSignIn(): Promise<boolean> {
    const state = this.state!;
    const mine = own(state);
    const session = this.deps.session();
    if (mine.status !== 'listed' || session === null || this.keys === null) return false;
    if (this.registered?.session === session && this.registered.device === mine.device) return false;
    if (this.refusedSession === session || !this.due('signin')) return false;
    if (todo(state).some((task) => task.do.type === 'register')) return false;
    const first = this.newestOwn()?.entries[0]?.hash;
    const known = this.lists.some((list) => b64(list.entries[0].hash) === first);
    const outcome = await this.register(known ? first! : null);
    if (outcome === 'done') this.retries.delete('signin');
    else if (outcome === 'retry') this.fail('signin');
    else this.refusedSession = session;
    return true;
  }

  /**
   * Write the remove entries for those of `devices` still active on my list.
   * Changes no state; the list is read again afterwards.
   */
  private async removeEntries(
    devices: readonly string[],
    keys: DeviceKeys | null = this.keys,
  ): Promise<Outcome> {
    if (keys === null) return 'handled';
    const me = await this.api.me();
    if (!me.ok) return refusal(me);
    const read = await this.readLists(this.deps.userId, me.value.lists);
    if ('tooNew' in read) return 'wait';
    const list = read.lists.reduce<e2ee.DeviceList | undefined>(
      (newest, one) => (!newest || one.generation > newest.generation ? one : newest),
      undefined,
    );
    if (!list) return 'handled';
    const sent = await this.sendRemovals(keys, list, devices);
    if (sent === 'conflict') {
      this.needSync = true;
      return 'retry';
    }
    if (sent !== 'sent') return sent;
    if (own(this.state!).status !== 'removed') await this.sync();
    return 'handled';
  }

  /** The remove entries for those of `devices` active on `base`, written on it and sent. */
  private async sendRemovals(
    keys: DeviceKeys,
    base: e2ee.DeviceList,
    devices: readonly string[],
  ): Promise<'sent' | 'conflict' | 'retry' | 'wait'> {
    let list = base;
    const from = list.head.number + 1;
    const entries: Uint8Array[] = [];
    for (const device of devices) {
      let subject: e2ee.ActiveDevice | undefined;
      for (const one of list.active) {
        if (uuidText(await e2ee.deviceId(one.sign)) === device) subject = one;
      }
      if (!subject) continue;
      const entry = await writeEntry(keys.sign, {
        kind: 'remove',
        user: this.user,
        generation: list.generation,
        number: list.head.number + 1,
        previous: list.head.hash,
        subject: { sign: subject.sign, seal: subject.seal, role: subject.role === 'recovery' ? 2 : 1 },
      });
      const next = await e2ee.continueList(list, entry);
      if ('outcome' in next) return 'wait';
      list = next;
      entries.push(entry);
    }
    if (entries.length > 0) {
      const sent = await this.api.addEntries(this.deps.userId, {
        generation: list.generation,
        from,
        entries: entries.map(b64),
      });
      if (!sent.ok) {
        if (sent.code === 'CONFLICT') return 'conflict';
        // Kept, and tried again when something is new: the rules would ask at once
        return refusal(sent) === 'retry' ? 'retry' : 'wait';
      }
    }
    return 'sent';
  }

  /**
   * Seal one part of the older keys this device can open to `device`, newest
   * first, and store how far it got.
   */
  private async sealHistory(task: number, device: string): Promise<Outcome> {
    const keys = this.keys;
    if (keys === null) return 'retry';
    const list = this.ownList();
    if (!list) {
      this.needSync = true;
      return 'retry';
    }
    const current: Head = { generation: list.generation, number: list.head.number, hash: b64(list.head.hash) };
    if (!mayHandOver(this.state!, current, device)) return 'wait';
    const limit = this.deps.historyBatch ?? HISTORY_BATCH;
    const mark = this.history[device];
    const before = mark?.task === task ? mark.before : undefined;
    const missing = await this.api.missingKeys(device, before, limit);
    if (!missing.ok) {
      if (missing.status !== 400) return this.historyRefusal(missing);
      // The key it stopped at is gone, or the device is no longer on the list
      if (before !== undefined) {
        await this.markHistory(device, null);
        return 'more';
      }
      return this.historyRefusal(missing);
    }
    const me = uuidText(keys.sign.deviceId);
    const seals: { keyRef: string; sealed: string }[] = [];
    for (let at = 0; at < missing.value.length; at += KEY_REFS_PER_READ) {
      const refs = missing.value.slice(at, at + KEY_REFS_PER_READ).map((key) => key.ref);
      const reply = await this.api.keys(refs);
      if (!reply.ok) return this.historyRefusal(reply);
      for (const key of reply.value) {
        const sealed = await this.sealFor(key, me, list, device);
        if (sealed !== null) seals.push({ keyRef: key.ref, sealed });
      }
    }
    if (this.stopping.signal.aborted) return 'retry';
    if (seals.length > 0) {
      const sent = await this.api.postSeals(device, seals);
      if (!sent.ok) return this.historyRefusal(sent);
    }
    const last = missing.value[missing.value.length - 1];
    if (missing.value.length >= limit && last) {
      await this.markHistory(device, { task, before: last.ref });
      return 'more';
    }
    await this.markHistory(device, null);
    return 'done';
  }

  /** The task stays: the rules drop it when the device is no longer on the list. */
  private async historyRefusal(reply: Reply<unknown> & { ok: false }): Promise<Outcome> {
    if (refusal(reply) === 'retry') return 'retry';
    this.needSync = true;
    return 'wait';
  }

  private async markHistory(device: string, mark: { task: number; before: string } | null): Promise<void> {
    const marks = { ...this.history };
    if (mark === null) delete marks[device];
    else marks[device] = mark;
    await this.deps.store.patch(this.deps.userId, { history: marks });
    this.history = marks;
  }

  /** `key` sealed to `target`, or null if this device can't open it or must not. */
  private async sealFor(
    key: EeKeyDto,
    me: string,
    list: e2ee.DeviceList,
    target: string,
    may: typeof mayHandOver = mayHandOver,
  ): Promise<string | null> {
    const mine = key.seals.find((seal) => seal.device === me);
    const bytes = e2ee.base64UrlToBytes(key.header);
    const sealed = mine && e2ee.base64UrlToBytes(mine.sealed);
    if (!bytes || !sealed) return null;
    try {
      const header = await e2ee.readHeaderOuter(bytes);
      if ('outcome' in header || b64(header.keyRef) !== key.ref) return null;
      const head = header.members.find((member) => e2ee.equal(member.user, this.user))?.head;
      if (!head) return null;
      const named: Head = { generation: head.generation, number: head.number, hash: b64(head.hash) };
      if (!may(this.state!, named, target)) return null;
      const opened = await openSeal(sealed, header, this.keys!.sign.deviceId, this.keys!.seal);
      if ('outcome' in opened) return null;
      const again = await sealKey(header, opened, list, uuidBytes(target) as e2ee.DeviceId);
      return again.ok ? b64(again.value) : null;
    } catch (error) {
      logger.warn('[e2ee] a key could not be handed over', (error as Error)?.name);
      return null;
    }
  }

  private async startList(generation: number): Promise<Outcome> {
    // Registered before the first list, so the server knows the session
    const registered = await this.register(null);
    if (typeof registered === 'object') {
      // The server has a list by now and wants a consent for it: reading it drops this task
      this.needSync = true;
      return 'retry';
    }
    if (registered !== 'done') return registered;
    if (this.stopping.signal.aborted) return 'retry';
    const keys = this.keys!;
    const entry = await writeFirstEntry(keys.sign, this.user, generation, keys.seal.public);
    const reply = await this.api.createList(b64(entry));
    if (reply.ok) {
      this.needSync = true;
      return 'done';
    }
    // Another device started one first: reading it drops this task
    if (reply.code === 'CONFLICT') {
      this.needSync = true;
      return 'retry';
    }
    return refusal(reply);
  }

  private async newKeys(keepOld: boolean): Promise<Outcome> {
    const made = await generateDeviceKeys();
    const oldKeys = keepOld && this.stored ? [this.stored, ...this.oldStored] : [];
    // Not applied again on another state: that would drop the keys stored there
    const answer = await this.change(
      { type: 'keys', device: uuidText(made.keys.sign.deviceId), seal: b64(made.keys.seal.public) },
      { keys: made.stored, oldKeys, registered: null },
      false,
    );
    if (answer === null) return 'handled';
    this.keys = made.keys;
    this.stored = made.stored;
    this.oldStored = oldKeys;
    this.registered = null;
    return 'handled';
  }

  private async fetchNote(): Promise<Outcome> {
    const keys = this.keys;
    if (keys === null) return 'retry';
    const reply = await this.api.getNote(own(this.state!).device);
    // Not written yet
    if (!reply.ok) return reply.status === 404 ? 'retry' : refusal(reply);
    const list = this.ownList();
    if (!list) {
      this.needSync = true;
      return 'retry';
    }
    let fact;
    try {
      const opened = await openNote(
        bytesOf(reply.value.note),
        { list, user: this.user, own: keys.sign.public },
        keys.seal,
      );
      if ('outcome' in opened) {
        logger.warn('[e2ee] a note was refused', opened.outcome);
        return 'wait';
      }
      fact = noteFactOf(opened.handover, this.user, () => undefined);
    } catch (error) {
      logger.warn('[e2ee] a note could not be read', (error as Error)?.name);
      return 'wait';
    }
    await this.change({ type: 'note', note: fact });
    return 'handled';
  }

  private async addEntry(device: string): Promise<Outcome> {
    const keys = this.keys;
    if (keys === null) return 'retry';
    const reply = await this.api.me();
    if (!reply.ok) return refusal(reply);
    const row = reply.value.devices.find((item) => item.id === device);
    const list = this.ownList();
    if (!list || row?.status === 'listed') {
      await this.sync();
      return 'handled';
    }
    if (!row) return { failed: 'gone' };
    if ((await this.consentOf(row, list)) === null) return { failed: 'consent' };
    // Looked up right before signing: a session ended meanwhile takes the yes with it
    const sessions = await this.api.sessions();
    if (!sessions.ok) return refusal(sessions);
    if (row.status !== 'waiting' || !sessions.value.some((item) => item.id === row.sessionId)) {
      this.needSync = true;
      return { failed: 'gone' };
    }
    const entry = await writeEntry(keys.sign, {
      kind: 'add',
      user: this.user,
      generation: list.generation,
      number: list.head.number + 1,
      previous: list.head.hash,
      subject: {
        sign: bytesOf(row.signKey) as e2ee.SignKey,
        seal: bytesOf(row.sealKey) as e2ee.SealKey,
        role: 1,
      },
      consent: bytesOf(row.consent!),
    });
    if (this.stopping.signal.aborted) return 'retry';
    const sent = await this.api.addEntries(this.deps.userId, {
      generation: list.generation,
      from: list.head.number + 1,
      entries: [b64(entry)],
    });
    // Added, or the list moved on: read it, and let the rules decide
    if (sent.ok || sent.code === 'CONFLICT') {
      await this.sync();
      return 'handled';
    }
    return refusal(sent);
  }

  private async writeNote(device: string): Promise<Outcome> {
    const keys = this.keys;
    if (keys === null) return 'retry';
    const list = this.ownList();
    if (!list) {
      await this.sync();
      return 'retry';
    }
    const written = await writeNote(
      keys.sign,
      list,
      uuidBytes(device) as e2ee.DeviceId,
      this.handover(),
    );
    if (!written.ok) return { failed: written.error };
    const reply = await this.api.putNote(device, b64(written.value));
    return reply.ok ? 'done' : refusal(reply);
  }

  /** The rules' note as the shared writer takes it. */
  private handover(): e2ee.Handover {
    const state = this.state!;
    const content = note(state);
    return {
      leftOut: Math.min(content.left_out, 0xffffffff),
      chats: content.chats.map(([chat, , point]) => ({
        chat: uuidBytes(chat) as e2ee.ChatId,
        number: point.number,
        hash: bytesOf(point.hash) as e2ee.Hash,
      })),
      people: content.people.map(([user, newest, older]) => {
        return {
          user: uuidBytes(user) as e2ee.UserId,
          lists: [...older, newest].map((head) => ({
            generation: head.generation,
            number: head.number,
            hash: bytesOf(head.hash) as e2ee.Hash,
          })),
        };
      }),
    };
  }

  /**
   * For this device itself, only the session that registered its keys is ended:
   * in any other, the person signed in again after being removed.
   */
  private async endSession(device: string): Promise<Outcome> {
    const current = this.deps.session();
    if (current === null) return 'retry';
    if (device === own(this.state!).device) {
      if (this.registered?.device !== device || this.registered.session !== current) return 'done';
      const reply = await this.api.endSession(current);
      if (!reply.ok && reply.status !== 404) return refusal(reply);
      this.ending = true;
      return 'done';
    }
    const me = await this.api.me();
    if (!me.ok) return refusal(me);
    if (this.stopping.signal.aborted) return 'retry';
    const session = me.value.devices.find((row) => row.id === device)?.sessionId;
    if (session && session !== current) {
      const reply = await this.api.endSession(session);
      if (!reply.ok && reply.status !== 404) return refusal(reply);
    }
    this.waiting = this.waiting.filter((item) => item.row.id !== device);
    return 'done';
  }

  private async deleteKeys(id: number): Promise<Outcome> {
    const answer = await this.change({ type: 'did', id }, { keys: null, oldKeys: [] }, false);
    if (answer === null) return 'handled';
    this.keys = null;
    this.stored = null;
    this.oldStored = [];
    return 'handled';
  }

  private async deleteState(): Promise<Outcome> {
    await this.deps.store.delete(this.deps.userId, this.saves);
    this.state = null;
    this.keys = null;
    this.stored = null;
    this.oldStored = [];
    this.registered = null;
    this.lasting = null;
    this.history = {};
    this.repair.clear();
    this.askedToKeep = false;
    this.text = null;
    this.parsed = null;
    this.listBytes = {};
    this.book.clear();
    this.checkedChats.clear();
    this.wanted.clear();
    this.times.clear();
    this.longest.clear();
    this.served.clear();
    this.opened.clear();
    this.headerQueue = [];
    this.heldHeaders.clear();
    this.workedHeaders.clear();
    this.ownWaiting.clear();
    this.lists = [];
    this.waiting = [];
    this.sessionOf.clear();
    this.retries.clear();
    if (this.ending) {
      this.halted = true;
      this.publishAs({ ...OFF_SNAPSHOT, phase: 'stopped', why: 'removed' });
    }
    // Otherwise the next turn finds nothing there and starts anew
    return 'handled';
  }

  // What the screens read

  private chatViews(state: State): Record<string, ChatView> {
    const views: Record<string, ChatView> = {};
    const me = this.deps.userId;
    for (const id of chatIds(state)) {
      const chat = chatOf(state, id);
      if (chat === null) continue;
      const other = this.withUser(id) ?? '';
      const is = mode(state, id);
      const last = chat.records[chat.records.length - 1];
      const at = this.times.get(id);
      const theirs = other === '' ? null : person(state, other);
      views[id] = {
        with: other,
        mode: is.type,
        asked:
          is.type === 'asked' && last
            ? { user: is.user, device: is.device, record: { number: last.number, hash: last.hash } }
            : null,
        turning: chat.turning === null ? null : chat.turning.on ? 'on' : 'off',
        finishing: finishing(state, id),
        seen: seen(state, id, other || me),
        lines: chat.records
          .filter((record) => record.kind !== 'other')
          .map((record) => ({
            number: record.number,
            kind: record.kind === 'on' ? 'on' : counts(state, record) ? 'off' : 'off_ignored',
            user: record.user,
            device: record.device,
            at: at?.get(record.bytes) ?? null,
          })),
        restarts: [me, other].flatMap((user) => {
          const count = user === '' ? 0 : (person(state, user)?.restarts ?? 0);
          return count > 0 ? [{ user, count }] : [];
        }),
        nobodyCanRead:
          theirs !== null && theirs.lists.length > 0 && nobodyCanRead(state, other),
        checked: this.checkedChats.has(id),
        tooNew: chat.rest === 'too_new' || !!theirs?.too_new || !!person(state, me)?.too_new,
        offers: [me, other].flatMap((user) => {
          const offer = user === '' ? null : devicesOffer(state, user);
          return offer ? [offer] : [];
        }),
      };
    }
    return views;
  }

  private publish(): void {
    const state = this.state;
    if (state === null || this.halted) return;
    const mine = own(state);
    let why: E2eeWhy | null = null;
    if (mine.status === 'removed') why = 'removed';
    else if (mine.status === 'stopped') why = stoppedBy(state);

    const active = new Map<string, E2eeDevice>();
    for (const entry of this.newestOwn()?.entries ?? []) {
      if (entry.kind === 'remove') {
        active.delete(entry.device);
      } else {
        active.set(entry.device, {
          id: entry.device,
          role: entry.role,
          thisDevice: entry.device === mine.device,
          addedBy: active.get(entry.device)?.addedBy ?? entry.by,
          removing: mine.removing.some((item) => item.device === entry.device),
          sendingHistory: todo(state).some(
            (task) => task.do.type === 'seal_history' && task.do.device === entry.device,
          ),
          sessionId: this.sessionOf.get(entry.device) ?? null,
        });
      }
    }
    const waiting: E2eeWaiting[] = [];
    for (const { row, consent } of this.waiting) {
      const ask = askAbout(state, row.id, consent);
      if (ask !== 'no' && !(row.id in mine.adding)) {
        waiting.push({
          id: row.id,
          ask,
          lastUsedAt: row.lastUsedAt,
          sessionId: row.sessionId,
          // Read before it counted as waiting: a row without a consent is not in the list
          consent: row.consent!,
        });
      }
    }
    const tells = todo(state).flatMap((task) =>
      task.do.type === 'tell' ? [{ id: task.id, what: task.do.what }] : [],
    );
    const phase =
      mine.status === 'removed' ? 'stopped' : mine.status === 'unstarted' ? 'starting' : mine.status;
    this.publishAs({
      phase,
      why,
      deviceId: mine.device,
      devices: [...active.values()],
      waiting,
      tells,
      startingOver: mine.starting !== null,
      lastingStorage: this.lasting,
      sendsFiles: true,
      reacts: true,
      leader: null,
      chats: this.chatViews(state),
      finishingUnknown: finishingUnknown(state),
      saves: this.saves,
      unanswered: false,
    });
  }
}
