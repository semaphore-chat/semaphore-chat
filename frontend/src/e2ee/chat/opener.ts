/**
 * The one place where encrypted messages are opened, in every tab. A tab reads the account record itself (state,
 * accepted lists, its own keys) and never writes it; what a header says goes to the leading tab, which checks it
 * again. Opened text and sending keys stay in memory. Nothing here logs content.
 */
import { e2ee } from '@semaphore-chat/shared';
import { e2EeKeysControllerGetKeys } from '../../api-client/sdk.gen';
import type { EeKeyDto } from '../../api-client/types.gen';
import type { Message, OpenedReactions, SealedState, Span, SpanType } from '../../types/message.type';
import { logger } from '../../utils/logger';
import { getAccessTokenUserId } from '../../utils/tokenService';
import { loadDeviceKeys, openMessage, openSeal, type DeviceKeys } from '../crypto';
import { e2eeBadSeal, e2eeHeaders, getE2eeSnapshot } from '../device';
import { ListBook } from '../device/lists';
import { DeviceStore, type Loaded } from '../device/store';
import { chat as chatOf, opening, type Seals, type State } from '../rules';
import { clearDmOrder } from './eventQueue';
import { clearFiles, forgetFiles, rememberFiles } from './files';
import { clearKeys, fetchKey, keepKey, openKeyOf, type OpenKey } from './keyCache';
import { clearOpenedStore, dropOpened, keepOpened, dropSet, keepSet, openedOf, setOf, type Opened } from './openedStore';
import { mergeSets, needsSets, withoutSet } from './reactions';
import { needsOpening, nothingUnsealed, sealedQuote, unopened } from './rows';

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
  headers(dm: string, withUser: string, headers: readonly string[], waiting: boolean): void;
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

/** The devices that the lists last read say are removed, as `user device`. */
let removedNow: ReadonlySet<string> = new Set();
const removalListeners = new Set<() => void>();

/** Whether a list of the person has an entry that removed the device: ask when a row is drawn. */
export const isRemovedDevice = (user: string | null, device: string | null): boolean =>
  removedNow.has(`${user} ${device}`);

/** For `useSyncExternalStore`: a new set when the lists say something else. */
export const removedDevices = (): ReadonlySet<string> => removedNow;

export function subscribeRemovedDevices(listener: () => void): () => void {
  removalListeners.add(listener);
  return () => removalListeners.delete(listener);
}

function setRemoved(next: ReadonlySet<string>): void {
  if (next.size === removedNow.size && [...next].every((one) => removedNow.has(one))) return;
  removedNow = next;
  for (const listener of removalListeners) listener();
}

async function removals(book: ListBook, users: readonly string[]): Promise<Set<string>> {
  const found = new Set<string>();
  for (const user of users) {
    for (const list of book.of(user)) {
      for (const entry of list.entries) {
        if (entry.kind === 3) found.add(`${user} ${e2ee.bytesToUuid(await e2ee.deviceId(entry.subject))}`);
      }
    }
  }
  return found;
}

/** Sign-out: nothing opened stays, and nothing under way is written. */
export function clearOpened(): void {
  generation += 1;
  account = null;
  told.clear();
  openingKeys.clear();
  clearKeys();
  clearOpenedStore();
  clearFiles();
  clearDmOrder();
  setRemoved(new Set());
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
  const asked = generation;
  const loaded = await deps.load(me);
  if (loaded.kind !== 'ok' || loaded.keys === null) return null;
  const book = new ListBook();
  await book.addStored(loaded.record.lists ?? {});
  const older = await Promise.all(
    loaded.record.oldKeys.map((stored) => loadDeviceKeys(async () => stored, 5_000).catch(() => null)),
  );
  const removed = await removals(book, Object.keys(loaded.record.lists ?? {}));
  if (asked === generation) setRemoved(removed);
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

/** Read the lists again, so that the marks of what is shown follow them. */
export async function refreshRemovedDevices(): Promise<void> {
  const me = deps.me();
  if (me) await currentAccount(me);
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
  const header = await e2ee.readHeader(bytes, {
    keyRef: outer.keyRef,
    chat,
    people,
    me: people[0],
    lists: [...mine.book.of(mine.me), ...mine.book.of(other)],
  });
  // The leading tab hears of every header of this chat, also one this tab can't open. One that
  // waits for a list is told each time its key is asked for.
  const waiting = 'outcome' in header && header.outcome === 'waiting';
  if (asked === generation && !told.has(ref)) {
    if (!waiting) told.add(ref);
    deps.headers(dm, other, [row.header], waiting);
  }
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
    // Only for this device: an older pair's seal is not one the leading tab could ask to have made again
    if (keys === mine.keys[0] && asked === generation && !told.has(report)) {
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

/** The row `blank` with what was opened, and nothing of the server's where the content decides. */
const filled = (blank: Message, opened: Opened): Message => ({
  ...blank,
  ...nothingUnsealed(),
  attachments: rememberFiles(blank.id, opened.files ?? []),
  sealedFiles: opened.files ?? [],
  directMessageGroupId: opened.chat,
  authorId: blank.authorId === null ? null : opened.author,
  spans: opened.spans,
  sealed: opened.sealed,
  revision: opened.revision,
  editedAt: opened.editedAt,
  sealedState: opened.state,
  replyToId: opened.replyTo,
  replyTo: sealedQuote(opened.replyTo),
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
    sealedState: { state, keyRef, revision, device: null },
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
    files: read.content.body.files,
    replyTo: read.content.body.replyTo ?? null,
    editedAt: blank.editedAt,
    state: {
      state: 'open',
      keyRef: ref,
      revision,
      device: e2ee.bytesToUuid(read.device),
    },
  };
  if (asked !== generation) return blank;
  keepOpened(blank.id, opened);
  return filled(blank, opened);
}

/**
 * One person's sealed set of reactions, on a sealed or a readable message: taken only from one of the chat's two
 * people, and only as it names this chat, this message, that person and that revision.
 */
async function openSet(
  page: Page,
  messageId: string,
  row: NonNullable<Message['sealedReactions']>[number],
  mine: Account,
  other: string,
): Promise<OpenedReactions | null> {
  const asked = generation;
  const { userId, revision, sealed } = row;
  const done = (state: OpenedReactions['state'], emoji: readonly string[] = []): OpenedReactions | null => {
    if (asked !== generation) return null;
    keepSet(messageId, { chat: page.dm, userId, revision, sealed, state, emoji });
    return { userId, revision, state, emoji };
  };
  if (userId !== mine.me && userId !== other) return done('damaged');
  const before = setOf(messageId, userId);
  const settled = before?.state === 'open' || before?.state === 'damaged';
  if (before && settled && before.chat === page.dm && (before.revision > revision || before.sealed === sealed)) {
    return { userId, revision: before.revision, state: before.state, emoji: before.emoji };
  }
  const bytes = e2ee.base64UrlToBytes(sealed);
  const chat = idBytes(page.dm) as e2ee.ChatId | null;
  const message = idBytes(messageId) as e2ee.MessageId | null;
  const author = idBytes(userId) as e2ee.UserId | null;
  if (!bytes || !chat || !message || !author) return done('damaged');
  const expected = { kind: 'reactions' as const, chat, message, revision, rowAuthor: author, shownAuthor: null };
  const outer = e2ee.readMessageOuter(bytes, expected);
  if ('outcome' in outer) return done(outer.outcome === 'tooNew' ? 'too_new' : 'damaged');
  const ref = b64(outer.keyRef);
  const found = await keyFor(ref, page.dm, other, mine);
  // A key that is damaged says nothing against the set's own bytes, which must not be written over
  const keyIs = (state: SealedState['state']) => done(state === 'damaged' ? 'key_damaged' : state);
  if (!isKey(found)) {
    const is = opening(mine.state, ref, found);
    return keyIs(is === 'open' ? 'waiting' : is);
  }
  if (!e2ee.equal(found.header.chat, chat)) return keyIs('damaged');
  const is = opening(mine.state, ref, { author_known: true, sealed: true, too_new: false, damaged: false });
  if (is !== 'open') return keyIs(is);
  const read = await openMessage(bytes, expected, found.header, found.key);
  if ('outcome' in read) {
    return done(read.outcome === 'tooNew' ? 'too_new' : read.outcome === 'waiting' ? 'waiting' : 'damaged');
  }
  if (read.content.kind !== 'reactions') return done('damaged');
  return done('open', read.content.emoji);
}

async function openSets(page: Page, row: Message): Promise<Message> {
  const asked = generation;
  const mine = await page.account;
  const other = await page.other;
  if (!mine || !other || asked !== generation) return row;
  const opened = await Promise.all(row.sealedReactions!.map((one) => openSet(page, row.id, one, mine, other)));
  return mergeSets(row, { openedReactions: opened.filter((one) => one !== null) });
}

/**
 * Of a DM's page read again after a reconnect: where it has a person's set at a lower revision than `before` (the
 * rows held as the read began), what the server holds is taken, as after it went back to a backup. Null where there
 * is none. Else `rows` that had one, read anew, and what takes the higher set off a held row.
 */
export function takeServerSets(
  dm: string,
  rows: readonly Message[],
  before: readonly Message[],
): Promise<{ readonly read: ReadonlyMap<string, Message>; readonly forget: (row: Message) => Message }> | null {
  const held = new Map(before.map((row) => [row.id, row.sealedReactions]));
  const gone = new Map<string, { userId: string; revision: number }[]>();
  const again = rows.filter((row) => {
    const lower = (row.sealedReactions ?? []).flatMap(({ userId, revision }) => {
      const old = held.get(row.id)?.find((one) => one.userId === userId);
      return old && old.revision > revision ? [{ userId, revision: old.revision }] : [];
    });
    if (lower.length > 0) gone.set(row.id, lower);
    return lower.length > 0;
  });
  if (again.length === 0) return null;
  for (const [message, sets] of gone) for (const set of sets) dropSet(message, set.userId, set.revision);
  const forget = (row: Message) =>
    (gone.get(row.id) ?? []).reduce((next, set) => withoutSet(next, set.userId, set.revision), row);
  return openMessages(dm, again.map((row) => ({ ...row, openedReactions: undefined }))).then((read) => ({
    read: new Map(read.map((row) => [row.id, row])),
    forget,
  }));
}

/** Whether a row of a DM has to go through `openMessages`: something to open, or something opened before. */
export const needsOpener = (row: Message): boolean =>
  needsOpening(row) || needsSets(row) || openedOf(row.id) !== undefined;

/**
 * The rows of a DM as the cache may hold them: encrypted ones opened, or marked as not open if that fails or
 * takes longer than `OPEN_WAIT_MS` (those are sent to `subscribeOpenedLate` once open). A readable row of a
 * message opened before is given as it was opened. Never rejects for a bad row. Rows with nothing encrypted about
 * them come back as they are.
 */
export async function openMessages(
  dm: string,
  rows: readonly Message[],
  signal?: AbortSignal,
): Promise<Message[]> {
  if (!rows.some(needsOpener)) return rows as Message[];
  const asked = generation;
  const blank = rows.map((row) => {
    if (row.deletedAt) {
      dropOpened(row.id);
      forgetFiles(row.id);
    }
    const known = row.sealed || row.deletedAt ? undefined : openedOf(row.id);
    return known?.chat === dm ? filled(unopened(row), known) : unopened(row);
  });
  const me = deps.me();
  const toRead = (row: Message) => !!row.sealed && row.sealedState?.state === 'waiting';
  const toOpen = (row: Message) => toRead(row) || needsSets(row);
  if (!me || !blank.some(toOpen)) return blank;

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
    if (!toOpen(row)) return;
    let opened = row;
    try {
      if (toRead(row)) opened = await openRow(page, row);
      // The text does not wait for the reactions
      if (!returned) done[at] = opened;
      if (needsSets(opened)) opened = await openSets(page, opened);
    } catch (error) {
      logger.warn('[e2ee] a message could not be opened', (error as Error)?.name);
    }
    if (!returned) {
      done[at] = opened;
      return;
    }
    if (asked !== generation || (opened.sealedState?.state === 'waiting' && !opened.openedReactions)) return;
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
