/**
 * What a row of an encrypted message may hold in the cache, and how one write of it meets another. Pure.
 */
import { SpanType, type Message, type SealedState, type Span } from '../../types/message.type';

/**
 * What the server puts in `spans` of an encrypted message, for apps that can't open it
 * (backend/src/messages/sealed.constants.ts). It never reaches a screen of this app.
 */
export const SEALED_STAND_IN = 'Update Semaphore Chat to read this';

const isStandIn = (spans: readonly Span[] | undefined) =>
  spans?.length === 1 && spans[0].type === SpanType.PLAINTEXT && spans[0].text === SEALED_STAND_IN;

/** Whether a row of a DM has anything to open or to take out. False for every readable one. */
export const needsOpening = (row: Message): boolean =>
  !!row.sealed || isStandIn(row.replyTo?.spans) || (!!row.deletedAt && isStandIn(row.spans));

/** A row without the server's stand-in text, and with an encrypted message marked as not open yet. */
export function unopened(row: Message): Message {
  if (!needsOpening(row)) return row;
  const replyTo = isStandIn(row.replyTo?.spans) ? { ...row.replyTo!, spans: [] } : row.replyTo;
  if (!row.sealed) {
    return { ...row, replyTo, spans: isStandIn(row.spans) ? [] : row.spans };
  }
  return { ...row, replyTo, spans: [], linkPreviews: null, sealedState: waitingState(row.revision ?? 0) };
}

export const waitingState = (revision: number): SealedState => ({
  state: 'waiting',
  keyRef: null,
  revision,
  device: null,
  removedDevice: false,
});

/** `next`, with what was opened (and what that was opened from) left as `old` has it. */
const keepContent = (old: Message, next: Message): Message => ({
  ...next,
  spans: old.spans,
  sealed: old.sealed,
  revision: old.revision,
  sealedState: old.sealedState,
  pendingSealed: old.pendingSealed,
  replyTo: old.replyTo,
  linkPreviews: old.linkPreviews,
  editedAt: old.editedAt,
});

/**
 * The row to cache when `next` arrives over `old`. A lower revision never replaces a higher one, a row that can't
 * be opened yet never replaces an opened one, and my own unsent text is not emptied by its echo.
 */
export function mergeRow(old: Message | undefined, next: Message): Message {
  if (!old?.sealed && !next.sealed && !next.sealedState) return next;
  const incoming = next.sealedState ? next : unopened(next);
  if (!old?.sealedState) {
    const mine = old?.sendStatus && incoming.sealedState && incoming.sealedState.state !== 'open';
    return mine ? { ...incoming, spans: old.spans } : incoming;
  }
  if (incoming.deletedAt) return incoming;
  // A readable answer about an encrypted message is not believed
  if (!incoming.sealed) return keepContent(old, incoming);
  const before = old.revision ?? 0;
  const after = incoming.revision ?? 0;
  if (after < before) return keepContent(old, incoming);
  const open = old.sealedState.state === 'open';
  const state = incoming.sealedState!.state;
  if (after === before && open && state !== 'open') return keepContent(old, incoming);
  if (after > before && open && state === 'waiting') {
    return { ...keepContent(old, incoming), pendingSealed: { sealed: incoming.sealed, revision: after } };
  }
  // A newer revision still waiting to be opened stays wanted
  const pending = old.pendingSealed;
  return { ...incoming, pendingSealed: pending && pending.revision > after ? pending : undefined };
}

/** A row that was opened after its place was written: applied only to the very bytes the row waits for. */
export function applyOpened(row: Message, opened: Message): Message {
  if (row.id !== opened.id || row.deletedAt || !opened.sealedState || opened.sealedState.state === 'waiting') {
    return row;
  }
  const pending = row.pendingSealed;
  const waits = pending
    ? pending.sealed === opened.sealed && pending.revision === opened.revision
    : !!row.sealedState &&
      row.sealedState.state !== 'open' &&
      row.sealed === opened.sealed &&
      row.revision === opened.revision;
  if (!waits) return row;
  return {
    ...row,
    spans: opened.spans,
    sealed: opened.sealed,
    revision: opened.revision,
    sealedState: opened.sealedState,
    pendingSealed: undefined,
    replyTo: opened.replyTo,
    editedAt: opened.editedAt,
  };
}
