/**
 * What a row of an encrypted message may hold in the cache, and how one write of it meets another. Pure.
 */
import type { MessageDto } from '../../api-client/types.gen';
import { SpanType, type Message, type SealedState, type Span } from '../../types/message.type';
import { mergeSets } from './reactions';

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

/**
 * Where each field of a sealed row comes from once it was opened. A new field of MessageDto has to be named here.
 * `server`: the server's latest word. `seal`: the sealed content, or what it was checked against (the author may
 * only become null, for a deleted account). `held`: as the row had it when it was opened. `none`: always empty.
 * `sets`: per person the higher revision, of all that arrived (`mergeSets`).
 */
export const FIELD_SOURCE = {
  reactions: 'server',
  sealedReactions: 'sets',
  replyCount: 'server',
  lastReplyAt: 'server',
  pinned: 'server',
  pinnedAt: 'server',
  pinnedBy: 'server',
  deletedAt: 'server',
  deletedBy: 'server',
  deletedByReason: 'server',
  id: 'seal',
  authorId: 'seal',
  directMessageGroupId: 'seal',
  spans: 'seal',
  sealed: 'seal',
  revision: 'seal',
  replyToId: 'seal',
  replyTo: 'seal',
  sentAt: 'held',
  editedAt: 'held',
  clientNonce: 'held',
  channelId: 'none',
  parentMessageId: 'none',
  attachments: 'seal',
  pendingAttachments: 'none',
  linkPreviews: 'none',
  webhook: 'none',
} as const satisfies Record<keyof MessageDto, 'server' | 'seal' | 'held' | 'none' | 'sets'>;

const SERVER_FIELDS = (Object.keys(FIELD_SOURCE) as (keyof MessageDto)[]).filter(
  (field) => FIELD_SOURCE[field] === 'server',
);

/** What no sealed row has, whatever the server puts there. Files are shown once they come from the content. */
export const nothingUnsealed = (): Partial<Message> => ({
  channelId: null,
  parentMessageId: null,
  attachments: [],
  sealedFiles: undefined,
  pendingAttachments: 0,
  linkPreviews: null,
  webhook: null,
});

/** The quote of an opened row: which message the sealed content names, and nothing the server says about it. */
export const sealedQuote = (id: string | null): Message['replyTo'] =>
  id === null ? null : { id, authorId: null, spans: [], sentAt: '', deletedAt: null, sealed: true };

/**
 * A row without the server's stand-in text, and with an encrypted message marked as not open yet; one that says it
 * is in a channel is damaged. A row marked before stays as it is.
 */
export function unopened(row: Message): Message {
  if (row.sealedState || !needsOpening(row)) return row;
  if (row.sealed) {
    const revision = row.revision ?? 0;
    const sealedState: SealedState = row.channelId
      ? { ...waitingState(revision), state: 'damaged' }
      : waitingState(revision);
    return { ...row, ...nothingUnsealed(), spans: [], replyTo: null, sealedState };
  }
  const replyTo = isStandIn(row.replyTo?.spans) ? { ...row.replyTo!, spans: [], sealed: true } : row.replyTo;
  // A removed encrypted message stays marked as one
  if (row.deletedAt && isStandIn(row.spans)) {
    return { ...row, ...nothingUnsealed(), spans: [], replyTo: null, sealedState: waitingState(0) };
  }
  return { ...row, replyTo, spans: isStandIn(row.spans) ? [] : row.spans };
}

export const waitingState = (revision: number): SealedState => ({
  state: 'waiting',
  keyRef: null,
  revision,
  device: null,
});

/** `old`, with only what the server decides taken from `next`. */
function fromServer(old: Message, next: Message): Message {
  const taken = Object.fromEntries(SERVER_FIELDS.map((field) => [field, next[field as keyof Message]]));
  return { ...old, ...taken, authorId: next.authorId === null ? null : old.authorId };
}

/**
 * The row to cache when `next` arrives over `old`. Once opened, a row takes from `next` what `FIELD_SOURCE` leaves
 * to the server, and newer content of the same author. A lower revision never replaces a higher one, a removed row
 * stays removed, and my own sent text is not emptied by its echo.
 */
export function mergeRow(old: Message | undefined, next: Message): Message {
  const row = mergeContent(old, next);
  if (!old) return row;
  if (row.deletedAt) {
    return row.openedReactions || row.pendingReactions
      ? { ...row, openedReactions: undefined, pendingReactions: undefined }
      : row;
  }
  // Sealed sets are kept by revision, whatever the content's is
  const merged = mergeSets(mergeSets(row, next), old);
  // A change on its way is only what the held row says: an incoming row may be a copy from before it was done
  const { pendingReactions } = old;
  return pendingReactions === merged.pendingReactions ? merged : { ...merged, pendingReactions };
}

function mergeContent(old: Message | undefined, next: Message): Message {
  if (!old?.sealed && !old?.sealedState && !next.sealed && !next.sealedState) return next;
  const incoming = next.sealedState ? next : unopened(next);
  const mine =
    !!(old?.sendStatus || old?.clientId) &&
    old.spans.length > 0 &&
    !!incoming.sealedState &&
    incoming.sealedState.state !== 'open' &&
    (incoming.revision ?? 0) === 0 &&
    (old.revision ?? 0) === 0 &&
    old.sealedState?.state !== 'open';
  if (mine) return { ...incoming, clientId: old.clientId, spans: old.spans };
  if (!old?.sealedState) return incoming;

  if (old.deletedAt) return incoming.deletedAt ? fromServer(old, incoming) : old;
  if (incoming.deletedAt) {
    return {
      ...fromServer(old, incoming),
      spans: [],
      attachments: [],
      sealedFiles: undefined,
      sealed: undefined,
      revision: undefined,
      pendingSealed: undefined,
      replyTo: null,
    };
  }
  // A readable answer about an encrypted message is not believed
  if (!incoming.sealed) return fromServer(old, incoming);
  const before = old.revision ?? 0;
  const after = incoming.revision ?? 0;
  if (after < before) return fromServer(old, incoming);
  const open = old.sealedState.state === 'open';
  const state = incoming.sealedState!.state;
  if (after === before && open && state !== 'open') return fromServer(old, incoming);
  if (after > before && open && state === 'waiting') {
    const pendingSealed = { sealed: incoming.sealed, revision: after, editedAt: incoming.editedAt };
    return { ...fromServer(old, incoming), pendingSealed };
  }
  // A newer revision still waiting to be opened stays wanted
  const pending = old.pendingSealed && old.pendingSealed.revision > after ? old.pendingSealed : undefined;
  // `device` tells that the row was open once
  const device = old.sealedState.device;
  if (!open && device === null) return { ...incoming, pendingSealed: pending };
  if (incoming.authorId !== null && incoming.authorId !== old.authorId) return fromServer(old, incoming);
  return {
    ...fromServer(old, incoming),
    spans: incoming.spans,
    attachments: incoming.attachments,
    sealedFiles: incoming.sealedFiles,
    sealed: incoming.sealed,
    revision: after,
    editedAt: incoming.editedAt,
    replyToId: state === 'open' ? incoming.replyToId : old.replyToId,
    replyTo: incoming.replyTo,
    sealedState: { ...incoming.sealedState!, device: incoming.sealedState!.device ?? device },
    pendingSealed: pending,
  };
}

/** A row that was opened after its place was written: applied only to the very bytes the row waits for. */
export function applyOpened(row: Message, opened: Message): Message {
  if (row.id !== opened.id || row.deletedAt || !opened.sealedState || opened.sealedState.state === 'waiting') {
    return row;
  }
  if (row.authorId !== null && row.authorId !== opened.authorId) return row;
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
    attachments: opened.attachments,
    sealedFiles: opened.sealedFiles,
    sealed: opened.sealed,
    revision: opened.revision,
    sealedState: opened.sealedState,
    pendingSealed: undefined,
    replyToId: opened.sealedState.state === 'open' ? opened.replyToId : row.replyToId,
    replyTo: opened.replyTo,
    editedAt: opened.editedAt,
  };
}

/** Whether a row's text is here to be edited, quoted or copied: not for an encrypted one that isn't open. */
export const rowOpen = (row: Message): boolean => !row.sealedState || row.sealedState.state === 'open';
