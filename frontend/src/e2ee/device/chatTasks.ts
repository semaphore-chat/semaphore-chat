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

/** How long a call about a chat may take: a slow server must not hold up the loop for good. */
export const CHAT_CALL_MS = 10_000;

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
  /** The records were read; `times` by the record's own bytes. */
  checked(chat: string, times: ReadonlyMap<string, string>): void;
  /** This session is not the one the server has for this device. */
  registerAgain(): void;
}

const userBytes = (id: string) => e2ee.uuidToBytes(id) as e2ee.UserId;
const chatBytes = (id: string) => e2ee.uuidToBytes(id) as e2ee.ChatId;

/** The server calls of this half, each given up as not answered after `ms`. */
export function boundedApi(api: DeviceApi, ms: number): DeviceApi {
  const within = <T>(call: Promise<Reply<T>>): Promise<Reply<T>> => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<Reply<T>>((resolve) => {
      timer = setTimeout(() => resolve({ ok: false, status: null, code: null }), ms);
    });
    return Promise.race([call, late]).finally(() => clearTimeout(timer));
  };
  return {
    ...api,
    lists: (id) => within(api.lists(id)),
    records: (chat) => within(api.records(chat)),
    postRecords: (chat, records) => within(api.postRecords(chat, records)),
    postKey: (body) => within(api.postKey(body)),
    deleteSeal: (ref, device) => within(api.deleteSeal(ref, device)),
  };
}

export async function fetchRecords(host: ChatHost, chat: string): Promise<Outcome> {
  const reply = await host.api.records(chat);
  if (!reply.ok) return refusal(reply) === 'retry' ? 'retry' : 'wait';
  return takeRecords(host, chat, reply.value);
}

/** The server's records, checked as far as they can be and given to the rules. */
async function takeRecords(host: ChatHost, chat: string, log: DmEncryptionDto): Promise<Outcome> {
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
  const answer = await host.change({ type: 'records', chat, with: other, chain, rest });
  if (answer === null) return 'retry';
  const times = new Map<string, string>();
  log.records.forEach((bytes, at) => {
    const time = log.times?.[at];
    if (time !== undefined) times.set(bytes, time);
  });
  host.checked(chat, times);
  return 'handled';
}

/** The records a refusal carries, if it carries them. */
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
): Promise<Outcome> {
  if (reply.code === 'E2EE_CHANGE_STALE') {
    const log = logOf(reply.body);
    return log === null ? 'retry' : takeRecords(host, chat, log);
  }
  // The rules know this one by this name
  if (reply.code === 'E2EE_SIGNER_UNKNOWN') return { failed: 'signer_unknown' };
  const message = (reply.body as { message?: unknown } | undefined)?.message;
  const says = typeof message === 'string' ? message : '';
  if (reply.status === 400 && says.startsWith('The session does not stand')) {
    host.registerAgain();
    return 'retry';
  }
  // The limit of a day, unlike the limit of a second, is not waited out
  if (reply.status === 429 && says.startsWith('Too many encryption changes')) {
    return { failed: 'too_many_changes' };
  }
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
  const reply = await host.api.postRecords(action.chat, records);
  return reply.ok
    ? takeRecords(host, action.chat, reply.value)
    : recordsRefused(host, action.chat, reply);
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
  const reply = await host.api.postRecords(action.chat, [e2ee.bytesToBase64Url(written.value)]);
  return reply.ok
    ? takeRecords(host, action.chat, reply.value)
    : recordsRefused(host, action.chat, reply);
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
): Promise<e2ee.Header | null> {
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
      return check.ok ? { ...outer, writer: entry.subject } : null;
    }
  }
  return null;
}

/**
 * The bytes of a header some tab read. Nothing that tab says is believed: it is
 * checked here, and only then told to the rules.
 */
export async function takeHeader(host: ChatHost, text: string): Promise<'done' | 'retry' | 'refused'> {
  const bytes = e2ee.base64UrlToBytes(text);
  if (bytes === null) return 'refused';
  try {
    const outer = await e2ee.readHeaderOuter(bytes);
    if ('outcome' in outer) return 'refused';
    const me = userBytes(host.userId);
    const [first, second] = outer.members;
    if (![first, second].some((member) => e2ee.equal(member.user, me))) return 'refused';
    const other = e2ee.equal(first.user, me) ? second.user : first.user;
    const writer = e2ee.bytesToUuid(outer.user);
    const withUser = e2ee.bytesToUuid(other);
    const chat = e2ee.bytesToUuid(outer.chat);
    if (writer === null || withUser === null || chat === null) return 'refused';
    // A chat this device knows with someone else is not renamed by a header
    const known = host.withUser(chat);
    if (known !== null && known !== withUser) return 'refused';
    const check = async (lists: readonly e2ee.DeviceList[]) =>
      checkedHeader(bytes, outer, me, [me, other], lists);
    let header = await check(await host.book.accepted(writer, host.people()));
    if (header === null) {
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
    const fact = headerFactOf(header, other as e2ee.UserId);
    return (await host.change({ type: 'header', header: fact })) === null ? 'retry' : 'done';
  } catch (error) {
    logger.warn('[e2ee] a header could not be taken', (error as Error)?.name);
    return 'refused';
  }
}
