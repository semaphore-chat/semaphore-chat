import type { e2ee } from '@semaphore-chat/shared';
import type { SendBlocked } from '../e2ee/chat/outbox';
export { SpanType, type Reaction, type FileMetadata, type LinkPreview } from '@semaphore-chat/shared';
import type { CreateMessageSpanDto, Message as WireMessage, ReplyToPreviewDto } from '@semaphore-chat/shared';

/**
 * A span as the client holds it. Spans from the server carry every field, but
 * a message being composed or sent optimistically only has the ones it set.
 * `specialKind` stays a plain string: the wire `SpanDto` the server returns
 * types it that way, while a send may only name 'here' / 'channel'.
 */
export type Span = Omit<CreateMessageSpanDto, 'specialKind'> & {
  specialKind?: string | null;
};

/** Lifecycle status for an optimistically-sent message (PR-13). */
export type SendStatus = 'pending' | 'failed';

/**
 * Frontend message type: the wire `Message` (@semaphore-chat/shared), where
 * spans may be drafts, plus two fields used for optimistic sending:
 *
 * - `sendStatus`: `'pending'` while a locally-created message is waiting for
 *   the server ack/echo, `'failed'` if the send timed out or errored.
 *   Absent (`undefined`) for every real, server-sourced message.
 * - `clientId`: the id the client generated for an optimistic message
 *   (equal to its `id` while pending/failed — see useOptimisticSendMessage).
 *   Used to correlate an optimistic cache entry with its eventual ack/echo
 *   so a retry or reconciliation can find the right row without relying on
 *   `id` staying stable.
 *
 * Both fields are CACHE-LOCAL ONLY — they live in the TanStack Query cache
 * and are never included in an outgoing socket payload. `NewMessagePayload`
 * (hooks/useSendMessage.ts) explicitly omits them from the wire type.
 */
export interface Message extends Omit<WireMessage, 'spans' | 'replyTo'> {
  spans: Span[];
  /** `sealed`: the quote of an encrypted message; its words come from the original, never the server. */
  replyTo: (Omit<ReplyToPreviewDto, 'spans'> & { spans: Span[]; sealed?: boolean }) | null;
  sendStatus?: SendStatus;
  /** Why the send failed, for the sender to read. Cache-local, like the others. */
  sendError?: string;
  /** Why the rules held an unsent message of an encrypted chat back. */
  sendBlocked?: SendBlocked | { readonly why: 'too_old' };
  clientId?: string;
  /**
   * Of an encrypted message: whether its text could be opened here. `spans` is the opened text when `open`
   * and empty otherwise, never what the server put in its place. Cache-local.
   */
  sealedState?: SealedState;
  /**
   * Of an opened encrypted message: the files its content names (their keys, so only in memory). `attachments`
   * shows them. An edit seals these again. Cache-local.
   */
  sealedFiles?: readonly e2ee.MessageFileRef[];
  /** A newer revision of an opened row that could not be opened yet: the row keeps its text until it can. */
  pendingSealed?: { sealed: string; revision: number; editedAt: string | null };
  /** Of a DM's message: its `sealedReactions` as opened here. `reactions` keeps the readable ones. Cache-local. */
  openedReactions?: OpenedReactions[];
  /** My reaction changes that are on their way, shown already. Cache-local. */
  pendingReactions?: PendingReaction[];
}

export interface OpenedReactions {
  readonly userId: string;
  readonly revision: number;
  /** Empty unless `open`. */
  readonly emoji: readonly string[];
  /** `key_damaged`: the bytes may well be fine, but the key they name can't be used here. */
  readonly state: SealedState['state'] | 'key_damaged';
}

export interface PendingReaction {
  readonly id: string;
  readonly userId: string;
  readonly emoji: string;
  readonly add: boolean;
}

export interface SealedState {
  state: 'open' | 'waiting' | 'too_new' | 'damaged';
  keyRef: string | null;
  revision: number;
  /**
   * The device that wrote it, kept once the row was open. Whether it has been removed since is asked when the
   * row is drawn (`isRemovedDevice`, e2ee/chat/opener.ts).
   */
  device: string | null;
}

/** The fields a message has before anything has happened to it. */
export const EMPTY_MESSAGE_FIELDS = {
  channelId: null,
  directMessageGroupId: null,
  pendingAttachments: 0,
  linkPreviews: null,
  replyCount: 0,
  lastReplyAt: null,
  pinned: false,
  pinnedAt: null,
  pinnedBy: null,
  editedAt: null,
  deletedAt: null,
  parentMessageId: null,
  replyToId: null,
  replyTo: null,
  webhook: null,
} satisfies Partial<Message>;
