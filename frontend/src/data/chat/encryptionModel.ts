/**
 * What the screens of an encrypted chat show (#1576), from what the device says
 * of it: what stands above or instead of the message box, the details, and
 * where the on and off lines go. Pure; the words are `encryptionWords.ts`.
 *
 * The box mirrors the gate (`e2ee/rules/outgoing.ts`): it takes the composer's
 * place where a send would not go.
 */
import type { NoEngineAnswer } from '../../e2ee/chat/withoutEngine';
import type { ChatView, E2eeSnapshot, RecordLine } from '../../e2ee/device';
import type { E2eeNeed } from '../../e2ee/device/need';
import { MAX_RECORDS } from '../../e2ee/rules';
import * as deviceWords from '../e2eeDeviceWords';
import * as words from './encryptionWords';
import type { Message } from '../../types/message.type';

export interface ChatKind {
  readonly isGroup: boolean;
  /** How many other members there are. */
  readonly others: number;
}

/** Encrypted, or turning so: files, GIFs and new reactions are not possible then. */
export const encryptedChat = (view: ChatView | null | undefined): boolean =>
  !!view && (view.mode !== 'readable' || view.turning === 'on');

export type Box =
  /** The message box as ever. */
  | { readonly kind: 'none' }
  /** The question was answered with "on": the record isn't stored yet. */
  | { readonly kind: 'turning' }
  | { readonly kind: 'asked'; readonly asked: NonNullable<ChatView['asked']> }
  | { readonly kind: 'finishing' }
  | { readonly kind: 'waiting' }
  | { readonly kind: 'stopped'; readonly why: 'started_over' | 'forked' | 'removed' }
  | { readonly kind: 'no_keys'; readonly write: boolean }
  | { readonly kind: 'too_old' }
  | { readonly kind: 'too_new'; readonly write: boolean };

const NONE: Box = { kind: 'none' };

/** Why no engine can run in this browser, or null where one does. */
export function noEngineOf(view: E2eeSnapshot): 'no_locks' | 'store' | null {
  if (view.phase === 'unreadable') return 'store';
  return view.why === 'no_web_locks' ? 'no_locks' : null;
}

export function boxFor({
  need,
  snapshot,
  view,
  kind,
  withoutEngine,
}: {
  need: E2eeNeed;
  snapshot: E2eeSnapshot;
  view: ChatView | null;
  kind: ChatKind | null;
  /** What a browser without an engine is told of this chat; undefined while it is asked. */
  withoutEngine?: NoEngineAnswer | null;
}): Box {
  if (need !== 'engine' || kind === null) return NONE;
  // A real group goes past the gate, unless this device knows the chat (dmSend's `reaches`)
  if (kind.isGroup && !view && kind.others >= 2) return NONE;
  if (noEngineOf(snapshot)) {
    if (!withoutEngine || !('blocked' in withoutEngine)) return NONE;
    const newer = snapshot.why === 'too_new';
    // Where the chat is known to be encrypted the choice could only be refused
    const write = !withoutEngine.encrypted && !(view && view.mode !== 'readable');
    if (withoutEngine.blocked === 'finishing_setup') return { kind: 'finishing' };
    if (withoutEngine.blocked === 'too_old') return { kind: 'too_old' };
    // The store can't be used: the choice to write readable is offered where the server has no records
    return newer ? { kind: 'too_new', write } : { kind: 'no_keys', write };
  }
  const readable = !view || view.mode === 'readable';
  if (readable) {
    if (view?.turning === 'on') return NONE;
    const finishing = view ? view.finishing : snapshot.finishingUnknown;
    return finishing ? { kind: 'finishing' } : NONE;
  }
  if (snapshot.phase === 'waiting') return { kind: 'waiting' };
  if (snapshot.phase === 'stopped') {
    const why = snapshot.why === 'started_over' || snapshot.why === 'forked' ? snapshot.why : 'removed';
    return { kind: 'stopped', why };
  }
  if (view.asked) return view.turning === 'on' ? { kind: 'turning' } : { kind: 'asked', asked: view.asked };
  return view.tooNew ? { kind: 'too_new', write: false } : NONE;
}

/** What the box says first: announced when it appears or changes. */
export function boxTitle(box: Box, { me, name, deviceId }: { me: string; name: string; deviceId: string | null }): string | null {
  switch (box.kind) {
    case 'none':
      return null;
    case 'turning':
      return words.TURNING_ON;
    case 'asked':
      return askedTitle(box.asked, { me, name, deviceId });
    case 'finishing':
      return words.FINISHING;
    case 'waiting':
      return words.WAITING_TITLE;
    case 'stopped':
      return { removed: deviceWords.REMOVED, forked: deviceWords.DISAGREE, started_over: words.STARTED_OVER_ELSEWHERE }[box.why];
    case 'no_keys':
      return words.NO_KEYS;
    case 'too_old':
      return deviceWords.TOO_OLD_BROWSER;
    case 'too_new':
      return words.UPDATE_TO_WRITE;
  }
}

/** Who turned encryption off, as the box and the details say it. */
export function askedTitle(
  { user, device }: { user: string; device: string },
  { me, name, deviceId }: { me: string; name: string; deviceId: string | null },
): string {
  if (user !== me) return words.offLine(name);
  return device === deviceId ? words.OFF_BY_ME : words.OFF_ELSEWHERE;
}

/** The row in the details of a 1:1; null: no row. */
export type Details =
  | { readonly state: 'off' }
  | { readonly state: 'not_ready'; readonly who: 'me' | 'them' }
  | { readonly state: 'failed_on'; readonly reason: 'other' | 'often' | 'full' }
  | { readonly state: 'turning'; readonly to: 'on' | 'off' }
  /** The other side turned it off: the box's words and its two choices. */
  | { readonly state: 'asked'; readonly asked: NonNullable<ChatView['asked']>; readonly canChoose: boolean }
  | {
      readonly state: 'on';
      /** False while the other side's "off" waits for a choice, or this device can't sign one. */
      readonly canTurnOff: boolean;
      readonly offFailed: boolean;
    };

export function detailsFor({
  settingOn,
  need,
  snapshot,
  view,
  kind,
  chat,
}: {
  settingOn: boolean;
  need: E2eeNeed;
  snapshot: E2eeSnapshot;
  view: ChatView | null;
  kind: ChatKind | null;
  chat: string;
}): Details | null {
  if (need !== 'engine' || kind === null || kind.isGroup || noEngineOf(snapshot)) return null;
  const encrypted = encryptedChat(view);
  if (!settingOn && !encrypted) return null;
  if (view?.turning) return { state: 'turning', to: view.turning };
  const tells = snapshot.tells.map((tell) => tell.what);
  if (view?.mode === 'asked' && view.asked) {
    return { state: 'asked', asked: view.asked, canChoose: snapshot.phase === 'listed' };
  }
  if (view && view.mode !== 'readable') {
    return {
      state: 'on',
      canTurnOff: view.mode === 'encrypted' && snapshot.phase === 'listed',
      offFailed: tells.some((what) => what.type === 'could_not_turn_off' && what.chat === chat),
    };
  }
  if (snapshot.phase !== 'listed') return { state: 'not_ready', who: 'me' };
  const failed = tells.find((what) => what.type === 'could_not_turn_on' && what.chat === chat);
  if (failed?.type !== 'could_not_turn_on') return { state: 'off' };
  if (failed.why === 'E2EE_PEOPLE_NOT_READY') return { state: 'not_ready', who: 'them' };
  if ((view?.lines[view.lines.length - 1]?.number ?? 0) >= MAX_RECORDS) return { state: 'failed_on', reason: 'full' };
  const often = failed.why === 'E2EE_CHANGES_FULL' || failed.why === '429';
  return { state: 'failed_on', reason: often ? 'often' : 'other' };
}

export interface PlacedLines {
  /** The lines that stand above a row, by its id. */
  readonly before: ReadonlyMap<string, readonly RecordLine[]>;
  /** The lines under the newest row. */
  readonly after: readonly RecordLine[];
  /** The rows above the first "on": their day headings say they aren't encrypted. */
  readonly readableDays: ReadonlySet<string>;
  /** Readable rows between an "on" and the next "off" that counts. */
  readonly unencrypted: ReadonlySet<string>;
}

const NO_LINES: PlacedLines = { before: new Map(), after: [], readableDays: new Set(), unencrypted: new Set() };

/**
 * Where each line goes among the rows, oldest first. Lines stand in record
 * order; the server's time only says between which rows. Without one, or with
 * one that goes back, a line stands above the first sealed row. A line that
 * belongs to a page not loaded is left out.
 */
export function placeLines(
  rows: readonly Message[],
  lines: readonly RecordLine[],
  { hasOlder, reachesPresent }: { hasOlder: boolean; reachesPresent: boolean },
): PlacedLines {
  if (lines.length === 0) return NO_LINES;
  const sealed = rows.findIndex((row) => !!row.sealed || !!row.sealedState);
  const before = new Map<string, RecordLine[]>();
  const after: RecordLine[] = [];
  let latest = -Infinity;
  let from = 0;
  let firstOn: number | null = null;
  /** Whether the chat was on above the oldest row, and where it changes after that. */
  let on = false;
  const changes = new Map<number, boolean>();
  const turns = (line: RecordLine, at: number | null) => {
    if (line.kind === 'off_ignored') return;
    if (at === null) on = line.kind === 'on';
    else changes.set(at, line.kind === 'on');
  };
  for (const line of [...lines].sort((a, b) => a.number - b.number)) {
    const at = line.at === null ? NaN : Date.parse(line.at);
    let index: number;
    if (at >= latest) {
      latest = at;
      index = rows.findIndex((row) => Date.parse(row.sentAt) >= at);
      // Older than everything loaded, with more to load
      if (index === 0 && hasOlder && Date.parse(rows[0].sentAt) > at) {
        turns(line, null);
        continue;
      }
    } else {
      index = sealed;
      if (index === 0 && hasOlder) {
        turns(line, null);
        continue;
      }
    }
    if (index === -1) {
      if (!reachesPresent) continue;
      index = rows.length;
    }
    index = Math.max(index, from);
    from = index;
    turns(line, index);
    if (line.kind === 'on') firstOn ??= index;
    const row = rows[index];
    if (!row) after.push(line);
    else before.set(row.id, [...(before.get(row.id) ?? []), line]);
  }
  const unencrypted = new Set<string>();
  rows.forEach((row, i) => {
    on = changes.get(i) ?? on;
    if (on && !row.sealed && !row.sealedState && !row.sendStatus) unencrypted.add(row.id);
  });
  return {
    unencrypted,
    before,
    after,
    readableDays: new Set(rows.slice(0, firstOn ?? 0).map((row) => row.id)),
  };
}

/**
 * The rows that say their device was removed since: the first of each run by one author that has such a row,
 * as `removed` says of a row.
 */
export function removedMarks(rows: readonly Message[], removed: (row: Message) => boolean): ReadonlySet<string> {
  const marked = new Set<string>();
  let before: { author: string | null; removed: boolean } | null = null;
  for (const row of rows) {
    const is = removed(row);
    if (is && !(before?.removed && before.author === row.authorId)) marked.add(row.id);
    before = { author: row.authorId, removed: is };
  }
  return marked;
}

/** What an unsent row offers besides Delete. */
export type UnsentAction = 'retry' | 'send' | 'use_devices' | 'turn_on' | 'start_over';

export interface Unsent {
  readonly text: string;
  readonly actions: readonly UnsentAction[];
  /** Whose devices `use_devices` is about, or whose restart `send` accepts. */
  readonly user?: string;
  /** The restarts `send` accepts, as the row was drawn. */
  readonly count?: number;
  /** It is only waiting: nothing went wrong. */
  readonly quiet?: boolean;
}

/** Why a message of an encrypted chat stays unsent, and the ways out. Null: the row's own words do. */
export function unsentFor(
  blocked: NonNullable<Message['sendBlocked']>,
  {
    me,
    name,
    view,
    removing,
    phase,
    why,
  }: {
    me: string;
    name: string;
    view: ChatView | null;
    removing: string | null;
    phase: E2eeSnapshot['phase'];
    why: E2eeSnapshot['why'];
  },
): Unsent | null {
  const who = 'user' in blocked ? (blocked.user === me ? null : name) : null;
  const offered = (user: string) => !!view?.offers?.some((offer) => offer.user === user);
  switch (blocked.why) {
    case 'turning_on':
      return view?.turning === 'on'
        ? { text: words.WAITING_FOR_ON, actions: [], quiet: true }
        : { text: words.COULD_NOT_SEND, actions: ['retry'] };
    case 'could_not_send':
    case 'no_draft':
      return { text: words.COULD_NOT_SEND, actions: ['retry'] };
    case 'started_over':
      return {
        text: words.startedOverUnsent(who),
        actions: ['send'],
        user: blocked.user,
        ...('count' in blocked ? { count: blocked.count } : {}),
      };
    case 'checking':
    case 'server_lost': {
      const text = blocked.why === 'checking' ? words.checkingUnsent(who) : words.serverLostUnsent(who);
      return {
        text,
        actions: offered(blocked.user) ? ['retry', 'use_devices'] : ['retry'],
        user: blocked.user,
      };
    }
    case 'removing':
      return { text: words.removingUnsent(removing), actions: ['retry'] };
    case 'no_record':
      return { text: words.NO_RECORD_UNSENT, actions: ['retry', 'turn_on'] };
    case 'no_list':
      return { text: words.noListUnsent(who), actions: ['retry'] };
    case 'too_new':
      return { text: words.UPDATE_TO_WRITE, actions: [] };
    case 'no_keys':
      return { text: words.NO_KEYS, actions: ['retry'] };
    case 'waiting':
      // Also the answer where the server doesn't know this listed device yet: nothing to say yes to then
      return phase === 'waiting'
        ? { text: words.WAITING_UNSENT, actions: ['start_over', 'retry'] }
        : { text: words.COULD_NOT_SEND, actions: ['retry'] };
    case 'finishing_setup':
      return { text: words.FINISHING, actions: ['retry'] };
    case 'stopped':
    case 'removed': {
      if (blocked.why === 'removed' || why === 'removed') return { text: deviceWords.REMOVED, actions: ['retry'] };
      if (phase !== 'stopped') return { text: words.COULD_NOT_SEND, actions: ['retry'] };
      const text = why === 'forked' ? deviceWords.DISAGREE : words.STARTED_OVER_ELSEWHERE;
      return { text, actions: ['retry'] };
    }
    // Nothing but Delete would help
    case 'files':
      return { text: words.NO_FILES, actions: [] };
    default:
      return null;
  }
}
