/**
 * The one place where encrypted messages are opened, in every tab. A tab reads the account record itself (state,
 * accepted lists, its own keys) and never writes it; what a header says goes to the leading tab, which checks it
 * again. Opened text and sending keys stay in memory. Nothing here logs content.
 */
import { e2ee } from '@semaphore-chat/shared';
import { e2EeKeysControllerGetKeys } from '../../api-client/sdk.gen';
import type { EeKeyDto } from '../../api-client/types.gen';
import type { Message, Span, SpanType } from '../../types/message.type';
import { logger } from '../../utils/logger';
import { getAccessTokenUserId } from '../../utils/tokenService';
import { loadDeviceKeys, openMessage, openSeal, type DeviceKeys } from '../crypto';
import { e2eeBadSeal, e2eeHeaders, getE2eeSnapshot } from '../device';
import { ListBook } from '../device/lists';
import { DeviceStore, type Loaded } from '../device/store';
import { chat as chatOf, opening, type Seals, type State } from '../rules';
import { clearDmOrder } from './eventQueue';
import { clearKeys, fetchKey, keepKey, openKeyOf, type OpenKey } from './keyCache';
import { clearOpenedStore, keepOpened, openedOf, type Opened } from './openedStore';
import { needsOpening, unopened } from './rows';

/** How long a page or a live event waits to be opened before it goes on as not open. */
export const OPEN_WAIT_MS = 1500;

export interface OpenerDeps {
  me(): string | null;
  load(userId: string): Promise<Loaded>;
  /** The number of the stored state as the engine last said, or 0 for unknown. */
  saves(): number;
  keys(refs: string[]): Promise<readonly EeKeyDto[] | null>;
  /** The other person of a DM as the app knows it, or null. */
  member(dm: string): Promise<string | null>;
  headers(dm: string, withUser: string, headers: readonly string[]): void;
  badSeal(keyRef: string, seal: string): void;
}

let store: DeviceStore | null = null;

const DEFAULTS: OpenerDeps = {
  me: getAccessTokenUserId,
  load: (userId) => (store ??= new DeviceStore()).load(userId),
  saves: () => {
    const snapshot = getE2eeSnapshot();
    return (snapshot.leader ?? snapshot).saves;
  },
  keys: async (refs) => (await e2EeKeysControllerGetKeys({ query: { refs } })).data ?? null,
  member: async () => null,
  headers: e2eeHeaders,
  badSeal: e2eeBadSeal,
};

let deps = DEFAULTS;

/** Without an argument: the defaults again. */
export function configureOpener(changed?: Partial<OpenerDeps>): void {
  deps = changed ? { ...deps, ...changed } : DEFAULTS;
}

/** What one account's record says, read once per state number. */
interface Account {
  readonly me: string;
  readonly state: State;
  readonly book: ListBook;
  /** This device's keys and its older ones. */
  readonly keys: readonly DeviceKeys[];
}

let generation = 0;
let account: { saves: number; read: Promise<Account | null> } | null = null;
/** Headers already told and seals already reported, so that a retry says nothing twice. */
const told = new Set<string>();
const openingKeys = new Map<string, Promise<OpenKey | Seals>>();

/** Sign-out: nothing opened stays, and nothing under way is written. */
export function clearOpened(): void {
  generation += 1;
  account = null;
  told.clear();
  openingKeys.clear();
  clearKeys();
  clearOpenedStore();
  clearDmOrder();
}

export const openerGeneration = (): number => generation;

type Late = (dm: string, messages: Message[]) => void;
const lateListeners = new Set<Late>();

/** Rows that were opened after they were given out as not open. */
export function subscribeOpenedLate(listener: Late): () => void {
  lateListeners.add(listener);
  return () => lateListeners.delete(listener);
}

async function readAccount(me: string): Promise<Account | null> {
  const loaded = await deps.load(me);
  if (loaded.kind !== 'ok' || loaded.keys === null) return null;
  const book = new ListBook();
  await book.addStored(loaded.record.lists ?? {});
  const older = await Promise.all(
    loaded.record.oldKeys.map((stored) => loadDeviceKeys(async () => stored, 5_000).catch(() => null)),
  );
  return { me, state: loaded.state, book, keys: [loaded.keys, ...older.filter((one) => one !== null)] };
}

function currentAccount(me: string): Promise<Account | null> {
  const saves = deps.saves();
  if (account && saves > 0 && account.saves === saves) return account.read;
  const read = readAccount(me).catch((error: unknown) => {
    logger.warn('[e2ee] could not read the stored keys', (error as Error)?.name);
    return null;
  });
  account = { saves, read };
  // A failed read is not remembered
  void read.then((found) => {
    if (!found && account?.read === read) account = null;
  });
  return read;
}

/** The other person the header and the seal are checked against; null if unknown or if the two sources differ. */
async function otherOf(state: State, dm: string): Promise<string | null> {
  const held = chatOf(state, dm)?.with || null;
  const member = await deps.member(dm).catch(() => null);
  if (held && member && held !== member) return null;
  return held ?? member;
}

const b64 = e2ee.bytesToBase64Url;
const idBytes = (id: string) => e2ee.uuidToBytes(id);

const UNKNOWN_AUTHOR: Seals = { author_known: false, sealed: false, too_new: false, damaged: false };
const NO_SEAL: Seals = { author_known: true, sealed: false, too_new: false, damaged: false };
const DAMAGED: Seals = { author_known: true, sealed: true, too_new: false, damaged: true };
const TOO_NEW: Seals = { author_known: true, sealed: true, too_new: true, damaged: false };

const isKey = (found: OpenKey | Seals): found is OpenKey => 'key' in found;

/** A key from the server's row: the header checked, then the seal made for one of my devices. */
async function openKey(ref: string, dm: string, other: string, mine: Account): Promise<OpenKey | Seals> {
  const asked = generation;
  const row = await fetchKey(ref, deps.keys);
  if (row === null) return UNKNOWN_AUTHOR;
  const bytes = e2ee.base64UrlToBytes(row.header);
  if (bytes === null) return DAMAGED;
  const outer = await e2ee.readHeaderOuter(bytes);
  if ('outcome' in outer) return outer.outcome === 'tooNew' ? TOO_NEW : DAMAGED;
  const people = [idBytes(mine.me), idBytes(other)] as [e2ee.UserId, e2ee.UserId];
  const chat = idBytes(dm) as e2ee.ChatId;
  if (
    b64(outer.keyRef) !== ref ||
    !e2ee.equal(outer.chat, chat) ||
    !outer.members.every((member) => people.some((one) => e2ee.equal(one, member.user)))
  ) {
    return DAMAGED;
  }
  // The leading tab hears of every header of this chat, also one this tab can't open
  if (asked === generation && !told.has(ref)) {
    told.add(ref);
    deps.headers(dm, other, [row.header]);
  }
  const header = await e2ee.readHeader(bytes, {
    keyRef: outer.keyRef,
    chat,
    people,
    me: people[0],
    lists: [...mine.book.of(mine.me), ...mine.book.of(other)],
  });
  if ('outcome' in header) {
    if (header.outcome === 'waiting') return UNKNOWN_AUTHOR;
    return header.outcome === 'tooNew' ? TOO_NEW : DAMAGED;
  }
  for (const keys of mine.keys) {
    const device = e2ee.bytesToUuid(keys.sign.deviceId);
    const seal = row.seals.find((one) => one.device === device);
    const sealed = seal && e2ee.base64UrlToBytes(seal.sealed);
    if (!seal || !sealed) continue;
    const opened = await openSeal(sealed, header, keys.sign.deviceId, keys.seal);
    if (!('outcome' in opened)) {
      const key = { header, key: opened };
      if (asked === generation) keepKey(ref, key);
      return key;
    }
    const report = `${ref} ${seal.sealed}`;
    if (asked === generation && !told.has(report)) {
      told.add(report);
      deps.badSeal(ref, seal.sealed);
    }
  }
  return NO_SEAL;
}

function keyFor(ref: string, dm: string, other: string, mine: Account): Promise<OpenKey | Seals> {
  const held = openKeyOf(ref);
  if (held) return Promise.resolve(held);
  const name = `${mine.me} ${dm} ${ref}`;
  let under = openingKeys.get(name);
  if (!under) {
    under = openKey(ref, dm, other, mine).finally(() => openingKeys.delete(name));
    openingKeys.set(name, under);
  }
  return under;
}

/** Whether a list of the writer has an entry that removed the writing device. */
async function removed(mine: Account, author: string, device: Uint8Array): Promise<boolean> {
  for (const list of mine.book.of(author)) {
    for (const entry of list.entries) {
      if (entry.kind === 3 && e2ee.equal(await e2ee.deviceId(entry.subject), device)) return true;
    }
  }
  return false;
}

const toSpan = (span: e2ee.MessageSpan): Span => ({
  type: span.type as SpanType,
  text: span.text ?? null,
  userId: span.userId ?? null,
  specialKind: span.specialKind ?? null,
  communityId: span.communityId ?? null,
  channelId: span.channelId ?? null,
  aliasId: span.aliasId ?? null,
  emojiId: span.emojiId ?? null,
  bold: span.bold ?? null,
  italic: span.italic ?? null,
  strikethrough: span.strikethrough ?? null,
  code: span.code ?? null,
});

/** The row `blank` with what was opened; a quote only where the sealed content and the server agree. */
const filled = (blank: Message, opened: Opened): Message => ({
  ...blank,
  spans: opened.spans,
  sealed: opened.sealed,
  revision: opened.revision,
  editedAt: opened.editedAt,
  sealedState: opened.state,
  replyTo: opened.replyTo === blank.replyToId ? blank.replyTo : null,
});

interface Page {
  readonly dm: string;
  readonly account: Promise<Account | null>;
  readonly other: Promise<string | null>;
}

async function openRow(page: Page, blank: Message): Promise<Message> {
  const asked = generation;
  const mine = await page.account;
  const other = await page.other;
  if (!mine || !other || asked !== generation) return blank;

  const revision = blank.revision ?? 0;
  const as = (state: 'waiting' | 'too_new' | 'damaged', keyRef: string | null): Message => ({
    ...blank,
    sealedState: { state, keyRef, revision, device: null, removedDevice: false },
  });
  const bytes = e2ee.base64UrlToBytes(blank.sealed!);
  const chat = idBytes(page.dm) as e2ee.ChatId | null;
  const message = idBytes(blank.id) as e2ee.MessageId | null;
  const author = blank.authorId === null ? null : (idBytes(blank.authorId) as e2ee.UserId | null);
  if (!bytes || !chat || !message || (blank.authorId !== null && !author)) return as('damaged', null);
  const expected = { kind: 'message' as const, chat, message, revision, rowAuthor: author, shownAuthor: author };
  const outer = e2ee.readMessageOuter(bytes, expected);
  if ('outcome' in outer) return as(outer.outcome === 'tooNew' ? 'too_new' : 'damaged', null);
  const writer = e2ee.bytesToUuid(outer.author)!;
  if (writer !== mine.me && writer !== other) return as('damaged', null);

  const before = openedOf(blank.id);
  if (before && before.chat === page.dm && before.author === writer) {
    // An older revision shown again, or the very bytes opened before
    if (before.revision > revision || before.sealed === blank.sealed) return filled(blank, before);
  }

  const ref = b64(outer.keyRef);
  const found = await keyFor(ref, page.dm, other, mine);
  if (!isKey(found)) {
    const is = opening(mine.state, ref, found);
    return as(is === 'open' ? 'waiting' : is, ref);
  }
  // A key opened before is for one chat
  if (!e2ee.equal(found.header.chat, chat)) return as('damaged', ref);
  const is = opening(mine.state, ref, { author_known: true, sealed: true, too_new: false, damaged: false });
  if (is !== 'open') return as(is, ref);
  const read = await openMessage(bytes, expected, found.header, found.key);
  if ('outcome' in read) {
    return as(read.outcome === 'tooNew' ? 'too_new' : read.outcome === 'waiting' ? 'waiting' : 'damaged', ref);
  }
  if (read.content.kind !== 'message') return as('damaged', ref);
  const opened: Opened = {
    chat: page.dm,
    author: writer,
    revision,
    sealed: blank.sealed!,
    spans: read.content.body.spans.map(toSpan),
    replyTo: read.content.body.replyTo ?? null,
    editedAt: blank.editedAt,
    state: {
      state: 'open',
      keyRef: ref,
      revision,
      device: e2ee.bytesToUuid(read.device),
      removedDevice: await removed(mine, writer, read.device),
    },
  };
  if (asked !== generation) return blank;
  keepOpened(blank.id, opened);
  return filled(blank, opened);
}

/**
 * The rows of a DM as the cache may hold them: encrypted ones opened, or marked as not open if that fails or
 * takes longer than `OPEN_WAIT_MS` (those are sent to `subscribeOpenedLate` once open). Never rejects for a bad
 * row. Rows with nothing encrypted about them come back as they are.
 */
export async function openMessages(
  dm: string,
  rows: readonly Message[],
  signal?: AbortSignal,
): Promise<Message[]> {
  if (!rows.some(needsOpening)) return rows as Message[];
  const asked = generation;
  const blank = rows.map(unopened);
  const me = deps.me();
  if (!me || !blank.some((row) => row.sealed)) return blank;

  const account = currentAccount(me);
  const page: Page = {
    dm,
    account,
    other: account.then((mine) => (mine ? otherOf(mine.state, dm) : null)).catch(() => null),
  };
  const done: (Message | undefined)[] = new Array(blank.length);
  let returned = false;
  let late: Message[] = [];
  const all = blank.map(async (row, at) => {
    if (!row.sealed) return;
    let opened = row;
    try {
      opened = await openRow(page, row);
    } catch (error) {
      logger.warn('[e2ee] a message could not be opened', (error as Error)?.name);
    }
    if (!returned) {
      done[at] = opened;
      return;
    }
    if (asked !== generation || opened.sealedState?.state === 'waiting') return;
    if (late.length === 0) {
      setTimeout(() => {
        const batch = late;
        late = [];
        if (asked !== generation) return;
        for (const listener of lateListeners) listener(dm, batch);
      }, 0);
    }
    late.push(opened);
  });

  let timer: ReturnType<typeof setTimeout> | undefined;
  let stop = () => {};
  const enough = new Promise<void>((resolve) => {
    stop = resolve;
    timer = setTimeout(resolve, OPEN_WAIT_MS);
    signal?.addEventListener('abort', stop, { once: true });
  });
  await Promise.race([Promise.all(all), enough]);
  clearTimeout(timer);
  signal?.removeEventListener('abort', stop);
  returned = true;
  if (asked !== generation) return blank;
  return blank.map((row, at) => done[at] ?? row);
}
