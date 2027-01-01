/**
 * The reactions of a message: the readable ones, the opened sealed sets (one per person) and my changes that are on
 * their way. Every reader of a message's reactions goes through `shownReactions`. Pure.
 */
import { e2ee } from '@semaphore-chat/shared';
import type { Message, OpenedReactions, PendingReaction, Reaction } from '../../types/message.type';

type Sealed = NonNullable<Message['sealedReactions']>[number];

export function shownReactions(
  message: Pick<Message, 'reactions' | 'openedReactions' | 'pendingReactions'>,
): Reaction[] {
  const { reactions, openedReactions, pendingReactions } = message;
  if (!openedReactions?.length && !pendingReactions?.length) return reactions;
  const shown = new Map((reactions ?? []).map((one) => [one.emoji, new Set(one.userIds)]));
  const put = (emoji: string, userId: string) => {
    const users = shown.get(emoji) ?? new Set<string>();
    shown.set(emoji, users.add(userId));
  };
  for (const set of openedReactions ?? []) {
    if (set.state === 'open') for (const emoji of set.emoji) put(emoji, set.userId);
  }
  for (const { emoji, userId, add } of pendingReactions ?? []) {
    if (add) put(emoji, userId);
    else shown.get(emoji)?.delete(userId);
  }
  return [...shown].flatMap(([emoji, users]) => (users.size > 0 ? [{ emoji, userIds: [...users] }] : []));
}

/** A person's set with one change; `same` where it already is so, `full` where it takes no more. */
export function applyChange(set: readonly string[], emoji: string, add: boolean): string[] | 'same' | 'full' {
  if (set.includes(emoji) === add) return 'same';
  if (!add) return set.filter((one) => one !== emoji);
  return set.length >= e2ee.MAX_REACTIONS ? 'full' : [...set, emoji];
}

/** Whether the set as sealed here has been read, whatever came of it; one that waits is tried again. */
const covered = (opened: readonly OpenedReactions[] | undefined, sealed: Sealed) =>
  !!opened?.some((one) => one.userId === sealed.userId && one.revision >= sealed.revision && one.state !== 'waiting');

/** Whether a row has a sealed set that still has to be opened. */
export const needsSets = (row: Message): boolean =>
  !row.deletedAt && !!row.sealedReactions?.some((sealed) => !covered(row.openedReactions, sealed));

/** Per person, the one `newer` prefers; the held list itself where nothing changes. */
function union<T extends { readonly userId: string }>(
  held: readonly T[] | undefined,
  more: readonly T[] | undefined,
  newer: (next: T, old: T) => boolean,
): T[] | undefined {
  let result = held as T[] | undefined;
  for (const next of more ?? []) {
    const old = result?.find((one) => one.userId === next.userId);
    if (!old) result = [...(result ?? []), next];
    else if (newer(next, old)) result = result!.map((one) => (one === old ? next : one));
  }
  return result;
}

/**
 * A lower revision changes nothing; a set that only waits does not hide one that was opened. At the same revision
 * whatever came of reading takes the place of waiting, so that it is not read again at every save.
 */
const newerOpened = (next: OpenedReactions, old: OpenedReactions) =>
  next.revision > old.revision
    ? next.state !== 'waiting' || old.state !== 'open'
    : next.revision === old.revision &&
      ((old.state === 'waiting' && next.state !== 'waiting') || (next.state === 'open' && old.state !== 'open'));

/** `row`, with whatever `from` has of sealed sets that is newer. Safe to apply twice. */
export function mergeSets(row: Message, from: Pick<Message, 'sealedReactions' | 'openedReactions'>): Message {
  const sealedReactions = union(row.sealedReactions, from.sealedReactions, (next, old) => next.revision > old.revision);
  const openedReactions = union(row.openedReactions, from.openedReactions, newerOpened);
  if (sealedReactions === row.sealedReactions && openedReactions === row.openedReactions) return row;
  return {
    ...row,
    ...(sealedReactions ? { sealedReactions } : {}),
    ...(openedReactions ? { openedReactions } : {}),
  };
}

/** `row` without a person's set at `revision` or below: one the server no longer holds. */
export function withoutSet(row: Message, userId: string, revision: number): Message {
  const stays = (one: { userId: string; revision: number }) => one.userId !== userId || one.revision > revision;
  const { sealedReactions, openedReactions } = row;
  if ((sealedReactions?.every(stays) ?? true) && (openedReactions?.every(stays) ?? true)) return row;
  return {
    ...row,
    sealedReactions: sealedReactions?.filter(stays),
    openedReactions: openedReactions?.filter(stays),
  };
}

export const withPending = (row: Message, change: PendingReaction): Message =>
  row.pendingReactions?.some((one) => one.id === change.id)
    ? row
    : { ...row, pendingReactions: [...(row.pendingReactions ?? []), change] };

export function withoutPending(row: Message, id: string): Message {
  if (!row.pendingReactions?.some((one) => one.id === id)) return row;
  const left = row.pendingReactions.filter((one) => one.id !== id);
  return { ...row, pendingReactions: left.length > 0 ? left : undefined };
}
