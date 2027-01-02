/**
 * The chat half of the engine: a chat's on/off records, what is handed back to
 * a server that lost it, and the headers that show a chat to be encrypted.
 * The rules decide; this reads, signs, posts and tells them what came.
 */
import { e2ee } from '@semaphore-chat/shared';
import type { DmEncryptionDto } from '../../api-client/types.gen';
import { logger } from '../../utils/logger';
import { writeRecord, type DeviceKeys, type RecordChange } from '../crypto';
import {
  chat as chatOf,
  headerFactOf,
  own,
  readRecords,
  type Action,
  type Answer,
  type Event,
  type State,
} from '../rules';
import type { DeviceApi, Reply } from './api';
import { ListBook, type AcceptedPeople } from './lists';

/** How long a server call may take: a slow server must not hold up the loop for good. */
export const CHAT_CALL_MS = 10_000;
/** The calls that carry much, or make the server check a password, get this many times as long. */
const LONG_CALL_FACTOR = 3;
const LONG_CALLS: ReadonlySet<string> = new Set<keyof DeviceApi>([
  'createList',
  'addEntries',
  'putNote',
  'missingKeys',
  'keys',
  'postSeals',
]);

/** The most records and entries in one request. */
const RECORDS_PER_REQUEST = 200;
const ENTRIES_PER_REQUEST = 200;

export type Outcome =
  /** The task is done: tell the rules. */
  | 'done'
  /** An event did it already, or it has to be seen again. */
  | 'handled'
  /** A part is done: the rest at once. */
  | 'more'
  /** No answer, or one to try again later. */
  | 'retry'
  /** What the server has can't be read: only something new looks again. */
  | 'wait'
  | { readonly failed: string };

/** A refusal goes to the rules; anything else is tried again. */
export function refusal(reply: Reply<unknown> & { ok: false }): Outcome {
  const { status, code } = reply;
  if (status === null || status === 401 || status === 429 || status >= 500) return 'retry';
  return { failed: code ?? String(status) };
}

/** What the engine lends this half. */
export interface ChatHost {
  readonly userId: string;
  readonly api: DeviceApi;
  readonly book: ListBook;
  state(): State | null;
  keys(): DeviceKeys | null;
  /** The accepted lists, by person, as the stored state has them. */
  people(): AcceptedPeople;
  change(event: Event): Promise<Answer | null>;
  /** Read a person's lists and give them to the rules. False if it can't be now. */
  readPerson(userId: string): Promise<boolean>;
  /** The other person of a chat, or null while nothing names them. */
  withUser(chat: string): string | null;
  /**
   * To be taken before the server is asked about a chat: says afterwards whether the answer is
   * still of this connection, with no change announced since.
   */
  stamp(chat: string): () => boolean;
  /** The rules took this log, of which `accepted` records passed the check. */
  took(chat: string, log: DmEncryptionDto, accepted: number, current: boolean): void;
  /** This session is not the one the server has for this device. */
  registerAgain(): void;
}

const userBytes = (id: string) => e2ee.uuidToBytes(id) as e2ee.UserId;
const chatBytes = (id: string) => e2ee.uuidToBytes(id) as e2ee.ChatId;

/** The server calls, each given up as not answered after `ms`, the long ones after some times that. */
export function boundedApi(api: DeviceApi, ms: number): DeviceApi {
  const within = <T>(call: Promise<T>, limit: number): Promise<T | Reply<never>> => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<Reply<never>>((resolve) => {
      timer = setTimeout(() => resolve({ ok: false, status: null, code: null }), limit);
    });
    return Promise.race([call, late]).finally(() => clearTimeout(timer));
  };
  const wrapped = {} as Record<string, unknown>;
  for (const [name, send] of Object.entries(api) as [string, (...args: unknown[]) => Promise<unknown>][]) {
    const limit = LONG_CALLS.has(name) ? ms * LONG_CALL_FACTOR : ms;
    wrapped[name] = (...args: unknown[]) => within(send(...args), limit);
  }
  return wrapped as unknown as DeviceApi;
}

export async function fetchRecords(host: ChatHost, chat: string): Promise<Outcome> {
  const current = host.stamp(chat);
  const reply = await host.api.records(chat);
  if (!reply.ok) return refusal(reply) === 'retry' ? 'retry' : 'wait';
  return takeRecords(host, chat, reply.value, current);
}

/** The server's records, checked as far as they can be and given to the rules. */
async function takeRecords(
  host: ChatHost,
  chat: string,
  answer: unknown,
  current: () => boolean,
): Promise<Outcome> {
  // An answer that is not a log is as no answer
  const log = logOf(answer);
  if (log === null) return 'retry';
  const me = host.userId;
  const other = host.withUser(chat);
  if (other === null) return 'wait';
  for (const person of [me, other]) {
    if (host.book.of(person).length === 0 && !(await host.readPerson(person))) return 'retry';
  }
  const records = log.records.map((text) => e2ee.base64UrlToBytes(text) ?? new Uint8Array());
  const read = async () => {
    const state = host.state();
    return state === null
      ? null
      : readRecords(state, chatBytes(chat), userBytes(me), userBytes(other), records, [
          ...host.book.of(me),
          ...host.book.of(other),
        ]);
  };
  let result = await read();
  if (result?.[1] === 'unchecked') {
    // An unknown signer: the lists may have moved on since they were read
    await host.readPerson(me);
    await host.readPerson(other);
    result = await read();
  }
  if (result === null) return 'retry';
  const [chain, rest] = result;
  const taken = await host.change({ type: 'records', chat, with: other, chain, rest });
  if (taken === null) return 'retry';
  host.took(chat, log, chain.length, current());
  return 'handled';
}

/** The records an answer or a refusal carries, if it carries them. */
function logOf(body: unknown): DmEncryptionDto | null {
  const { records, times } = (body ?? {}) as { records?: unknown; times?: unknown };
  const strings = (value: unknown): value is string[] =>
    Array.isArray(value) && value.every((item) => typeof item === 'string');
  return strings(records) ? { records, times: strings(times) ? times : [] } : null;
}

/** What a refused post of records means. */
async function recordsRefused(
  host: ChatHost,
  chat: string,
  reply: Reply<unknown> & { ok: false },
  current: () => boolean,
): Promise<Outcome> {
  if (reply.code === 'E2EE_CHANGE_STALE') return takeRecords(host, chat, reply.body, current);
  // The rules know this one by this name
  if (reply.code === 'E2EE_SIGNER_UNKNOWN') return { failed: 'signer_unknown' };
  if (reply.code === 'E2EE_SESSION_NOT_ON_DEVICE') {
    host.registerAgain();
    return 'retry';
  }
  // The limit of a day, unlike the limit of a second, is not waited out
  if (reply.code === 'E2EE_CHANGE_LIMIT') return { failed: 'too_many_changes' };
  return refusal(reply);
}

export async function handBackRecords(
  host: ChatHost,
  action: Extract<Action, { type: 'hand_back_records' }>,
): Promise<Outcome> {
  const state = host.state();
  if (state === null) return 'retry';
  // Only a listed device may post
  if (own(state).status !== 'listed') return 'wait';
  const records = (chatOf(state, action.chat)?.records ?? [])
    .slice(action.from, action.from + RECORDS_PER_REQUEST)
    .map((record) => record.bytes);
  if (records.length === 0) return 'done';
  const current = host.stamp(action.chat);
  const reply = await host.api.postRecords(action.chat, records);
  return reply.ok
    ? takeRecords(host, action.chat, reply.value, current)
    : recordsRefused(host, action.chat, reply, current);
}

export async function signRecord(
  host: ChatHost,
  action: Extract<Action, { type: 'sign_record' }>,
): Promise<Outcome> {
  const state = host.state();
  const keys = host.keys();
  if (state === null || keys === null) return 'retry';
  const other = host.withUser(action.chat);
  if (other === null) return 'wait';
  let previous: e2ee.Record | null = null;
  if (action.after !== null) {
    const held = chatOf(state, action.chat)?.records[action.after.number - 1];
    const hash = e2ee.base64UrlToBytes(action.after.hash);
    if (held?.hash !== action.after.hash || hash === null) {
      // Named but not held: read first
      return fetchRecords(host, action.chat);
    }
    previous = {
      kind: 'other',
      rawKind: 0,
      chat: chatBytes(action.chat),
      number: action.after.number,
      user: userBytes(host.userId),
      device: new Uint8Array(16) as e2ee.DeviceId,
      hash: hash as e2ee.Hash,
      bytes: new Uint8Array(),
    };
  }
  const change: RecordChange = action.on
    ? { kind: 'on', people: [userBytes(host.userId), userBytes(other)] }
    : { kind: 'off' };
  const written = await writeRecord(
    keys.sign,
    userBytes(host.userId),
    chatBytes(action.chat),
    previous,
    change,
    new Uint8Array(),
  );
  if (!written.ok) return { failed: written.error };
  const current = host.stamp(action.chat);
  const reply = await host.api.postRecords(action.chat, [e2ee.bytesToBase64Url(written.value)]);
  return reply.ok
    ? takeRecords(host, action.chat, reply.value, current)
    : recordsRefused(host, action.chat, reply, current);
}

export async function deleteOwnSeal(
  host: ChatHost,
  action: Extract<Action, { type: 'delete_own_seal' }>,
): Promise<Outcome> {
  const state = host.state();
  if (state === null) return 'retry';
  const reply = await host.api.deleteSeal(action.key, own(state).device);
  return reply.ok || reply.status === 404 ? 'done' : refusal(reply);
}

export async function handBackEntries(
  host: ChatHost,
  action: Extract<Action, { type: 'hand_back_entries' }>,
): Promise<Outcome> {
  const list = await acceptedAt(host, action.user, action.head);
  if (list === null) return 'wait';
  const entries = list.entries
    .slice(action.from, action.from + ENTRIES_PER_REQUEST)
    .map((entry) => e2ee.bytesToBase64Url(entry.bytes));
  if (entries.length === 0) return 'done';
  const reply = await host.api.addEntries(action.user, {
    generation: action.head.generation,
    from: action.from + 1,
    entries,
  });
  // The server's list says what is still lacking
  if (reply.ok || reply.code === 'CONFLICT') {
    return (await host.readPerson(action.user)) ? 'handled' : 'retry';
  }
  return refusal(reply) === 'retry' ? 'retry' : 'wait';
}

/** My whole list. One that replaces another needs a password, which only a tap has. */
export async function handBackList(
  host: ChatHost,
  action: Extract<Action, { type: 'hand_back_list' }>,
): Promise<Outcome> {
  const list = await acceptedAt(host, host.userId, action.head);
  if (list === null) return 'wait';
  const reply = await host.api.createList(e2ee.bytesToBase64Url(list.bytes));
  if (reply.ok || reply.code === 'CONFLICT') {
    return (await host.readPerson(host.userId)) ? 'handled' : 'retry';
  }
  return refusal(reply) === 'retry' ? 'retry' : 'wait';
}

async function acceptedAt(
  host: ChatHost,
  userId: string,
  head: { generation: number; number: number; hash: string },
): Promise<e2ee.DeviceList | null> {
  const lists = await host.book.accepted(userId, host.people());
  return (
    lists.find((list) => {
      const at = list.generation === head.generation ? list.hashAt(head.number) : undefined;
      return at !== undefined && e2ee.bytesToBase64Url(at) === head.hash;
    }) ?? null
  );
}

const SIGNATURE = 64;
const ENTRY_ROLE_AT = 4;
const APP = 1;

/** `headUnknown`: the writer's own head is on no list here. Such a header opens nothing. */
export type CheckedHeader = e2ee.Header & { readonly headUnknown?: true };

/**
 * A header whose signature fits a key of its writer. The reader stops before the
 * signature when the writer's own head is on no list here; the rules still want
 * to hear of it, so it is checked here against the key the device has on a list.
 */
async function checkedHeader(
  bytes: Uint8Array,
  outer: e2ee.HeaderOuter,
  me: e2ee.UserId,
  people: readonly [e2ee.UserId, e2ee.UserId],
  lists: readonly e2ee.DeviceList[],
): Promise<CheckedHeader | null> {
  const read = await e2ee.readHeader(bytes, {
    keyRef: outer.keyRef,
    chat: outer.chat,
    people,
    me,
    lists,
  });
  if (!('outcome' in read)) return read;
  if (read.outcome !== 'waiting') return null;
  for (const list of lists) {
    if (!e2ee.equal(list.user, outer.user)) continue;
    for (const entry of list.entries) {
      if (entry.bytes[ENTRY_ROLE_AT] !== APP) continue;
      if (!e2ee.equal(await e2ee.deviceId(entry.subject), outer.device)) continue;
      const check = await e2ee.verifySignature(
        entry.subject,
        'sending key',
        bytes.subarray(0, bytes.length - SIGNATURE),
        bytes.subarray(bytes.length - SIGNATURE),
      );
      return check.ok ? { ...outer, writer: entry.subject, headUnknown: true } : null;
    }
  }
  return null;
}

/** A header some tab read, for the chat the app has open with `with`. */
export interface TabHeader {
  readonly chat: string;
  readonly with: string;
  readonly header: string;
}

/** Null for what can't be read or checked: that says nothing about the store. */
async function checking<T>(work: () => Promise<T>): Promise<T | null> {
  try {
    return await work();
  } catch (error) {
    logger.warn('[e2ee] a header could not be read', (error as Error)?.name);
    return null;
  }
}

/** The rules have heard a header up to its writer's own head, which is on no list here yet. */
export interface HeadUnknown {
  readonly writer: string;
  /** The writer's own head as the header names it, as the stored state writes heads. */
  readonly head: { readonly generation: number; readonly number: number; readonly hash: string };
}

function headUnknownOf(outer: e2ee.HeaderOuter, writer: string): HeadUnknown | null {
  const head = outer.members.find((member) => e2ee.equal(member.user, outer.user))?.head;
  if (head === undefined) return null;
  const { generation, number, hash } = head;
  return { writer, head: { generation, number, hash: e2ee.bytesToBase64Url(hash) } };
}

/** What a header's bytes name as their writer and that head, unchecked. Null for what can't be read. */
export async function namedHead(header: string): Promise<HeadUnknown | null> {
  const bytes = e2ee.base64UrlToBytes(header);
  if (bytes === null) return null;
  const outer = await checking(() => e2ee.readHeaderOuter(bytes));
  if (outer === null || 'outcome' in outer) return null;
  return headUnknownOf(outer, e2ee.bytesToUuid(outer.user)!);
}

/**
 * Nothing the tab says is believed but which chat and person the app means: the
 * header is checked here, has to be of them, and only then is told to the rules.
 * A store that fails is thrown on, and the header stays.
 *
 * `again`: the rules heard this one while its writer's head was unknown. It is
 * checked against the lists held, without asking the server, and told again
 * only once they have that head.
 */
export async function takeHeader(
  host: ChatHost,
  told: TabHeader,
  again = false,
): Promise<'done' | 'retry' | 'refused' | HeadUnknown> {
  const bytes = e2ee.base64UrlToBytes(told.header);
  if (bytes === null) return 'refused';
  const outer = await checking(() => e2ee.readHeaderOuter(bytes));
  if (outer === null || 'outcome' in outer) return 'refused';
  const me = userBytes(host.userId);
  const [first, second] = outer.members;
  if (![first, second].some((member) => e2ee.equal(member.user, me))) return 'refused';
  const other = e2ee.equal(first.user, me) ? second.user : first.user;
  // Before the server is asked about anyone
  if (![me, other].some((member) => e2ee.equal(member, outer.user))) return 'refused';
  if (e2ee.bytesToUuid(outer.chat) !== told.chat || e2ee.bytesToUuid(other) !== told.with) return 'refused';
  // A chat this device knows with someone else is not renamed by a header
  const known = host.withUser(told.chat);
  if (known !== null && known !== told.with) return 'refused';
  const writer = e2ee.equal(outer.user, me) ? host.userId : told.with;
  const check = (lists: readonly e2ee.DeviceList[]) =>
    checking(() => checkedHeader(bytes, outer, me, [me, other], lists));
  let header = await check(await host.book.accepted(writer, host.people()));
  if (header === null) {
    if (again) return 'refused';
    // Lists not read yet: what the server has is read, and believed only if the header fits it
    const served = await host.api.lists(writer);
    if (!served.ok) return 'retry';
    const read = new ListBook();
    await read.addStored({ [writer]: served.value });
    if ((await check(read.of(writer))) === null) return 'refused';
    if (!(await host.readPerson(writer))) return 'retry';
    header = await check(await host.book.accepted(writer, host.people()));
    if (header === null) return 'refused';
  }
  const unknown = header.headUnknown === true;
  if (again && unknown) return headUnknownOf(outer, writer)!;
  const fact = headerFactOf(header, other as e2ee.UserId);
  if ((await host.change({ type: 'header', header: fact })) === null) return 'retry';
  return unknown ? headUnknownOf(outer, writer)! : 'done';
}
