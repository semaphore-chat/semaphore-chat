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
    if (withoutEngine.blocked === 'finishing_setup') return { kind: 'finishing' };
    if (withoutEngine.blocked === 'too_old') return { kind: 'too_old' };
    // The store can't be used: the choice to write readable is offered where the server has no records
    return newer ? { kind: 'too_new', write: true } : { kind: 'no_keys', write: true };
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
  if (view.asked) return { kind: 'asked', asked: view.asked };
  return view.tooNew ? { kind: 'too_new', write: false } : NONE;
}

/** The row in the details of a 1:1; null: no row. */
export type Details =
  | { readonly state: 'off' }
  | { readonly state: 'not_ready'; readonly who: 'me' | 'them' }
  | { readonly state: 'failed_on'; readonly reason: 'other' | 'often' | 'full' }
  | { readonly state: 'turning'; readonly to: 'on' | 'off' }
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
}

const NO_LINES: PlacedLines = { before: new Map(), after: [], readableDays: new Set() };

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
  for (const line of [...lines].sort((a, b) => a.number - b.number)) {
    const at = line.at === null ? NaN : Date.parse(line.at);
    let index: number;
    if (at >= latest) {
      latest = at;
      index = rows.findIndex((row) => Date.parse(row.sentAt) >= at);
      // Older than everything loaded, with more to load
      if (index === 0 && hasOlder && Date.parse(rows[0].sentAt) > at) continue;
    } else {
      index = sealed;
      if (index === 0 && hasOlder) continue;
    }
    if (index === -1) {
      if (!reachesPresent) continue;
      index = rows.length;
    }
    index = Math.max(index, from);
    from = index;
    if (line.kind === 'on') firstOn ??= index;
    const row = rows[index];
    if (!row) after.push(line);
    else before.set(row.id, [...(before.get(row.id) ?? []), line]);
  }
  return {
    before,
    after,
    readableDays: new Set(rows.slice(0, firstOn ?? 0).map((row) => row.id)),
  };
}
