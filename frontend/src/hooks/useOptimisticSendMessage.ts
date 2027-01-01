import { useCallback } from "react";
import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useCurrentUser } from "./useCurrentUser";
import {
  useSendMessage,
  type NewMessagePayload,
  type SendMessageResult,
  type MessageContext,
} from "./useSendMessage";
import { VoiceSessionType } from "../contexts/VoiceContext";
import {
  prependMessageToInfinite,
  removeOptimisticMessage,
  markOptimisticPending,
  isDetachedFromLiveEdge,
  OPTIMISTIC_ID_PREFIX,
} from "../utils/messageCacheUpdaters";
import {
  inFlightClientIds,
  messagesQueryKeyFor,
  reconcileAfterSend,
  type MessagesInfiniteData,
} from "../utils/optimisticSend";
import {
  discardAttachmentSend,
  hasAttachmentSend,
  pendingAttachmentCount,
  retryEncryptedSend,
  startAttachmentUploads,
  switchEncryptedSend,
  whileSending,
} from "../utils/attachmentSend";
import { EMPTY_MESSAGE_FIELDS, type Message } from "../types/message.type";
import { isDeletedWhileSending, newSendIdentity } from "../utils/sendAck";
import { isUnansweredSend, slowmodeWaitNow } from "../data/slowmode";
import { forgetDmSend } from "../data/chat/dmSend";

// reconcileAfterSend and the in-flight guard live in utils/optimisticSend.ts,
// shared with the attachment sender (utils/attachmentSend.ts).

export interface UseOptimisticSendMessageResult {
  /** `clientNonce` comes back for a send with no optimistic row (a detached list). */
  sendMessage: (payload: NewMessagePayload) => Promise<SendMessageResult & { clientNonce?: string }>;
  canSend: boolean;
}

/**
 * Wraps useSendMessage with an optimistic pending bubble: the message
 * appears immediately (before the server round-trip), then reconciles with
 * whichever of the ack / WS echo arrives first (see reconcileAfterSend and
 * prependOrReconcileOptimistic in messageCacheUpdaters.ts for both-order
 * safety — a render can never observe both the optimistic row and the real
 * message at once).
 *
 * Scope (v1):
 * - Only inserts optimistically in NORMAL mode at the LIVE EDGE. A detached
 *   normal-mode window (deep scrollback past MESSAGE_MAX_PAGES, #404) is
 *   guarded here directly (falls back to a plain send with no optimistic
 *   row); anchored mode is a wholly separate query key that this hook never
 *   touches, so it's excluded by construction. See the PR-13 report for why
 *   "skip" was chosen over "insert + force jump" for the detached case: the
 *   existing, regression-tested own-send detached-reset in
 *   messageHandlers.handleNewMessage already handles it correctly once the
 *   real echo lands, and duplicating that dance here would be fragile for
 *   very little value (perceived-latency wins matter at the live edge,
 *   which is not where a detached reader's attention is anyway).
 * - Messages with attachments don't come through here: useMessageFileUpload
 *   routes them to utils/attachmentSend.ts, which inserts the same kind of
 *   optimistic row and then runs the uploads.
 */
export function useOptimisticSendMessage(
  contextType: MessageContext,
  contextId: string,
): UseOptimisticSendMessageResult {
  const queryClient = useQueryClient();
  const { user: currentUser } = useCurrentUser();
  const { sendMessage: rawSendMessage, canSend } = useSendMessage(contextType);
  const queryKey = messagesQueryKeyFor(contextType, contextId);

  const sendMessage = useCallback(
    async (payload: NewMessagePayload): Promise<SendMessageResult & { clientNonce?: string }> => {
      const authorId = payload.authorId ?? currentUser?.id ?? null;
      const existing = queryClient.getQueryData<MessagesInfiniteData>(queryKey);

      // Scope guard: skip the optimistic row when detached from the live
      // edge (prependMessageToInfinite would no-op anyway, but skipping here
      // also avoids creating a 'pending'/'failed' row that would never be
      // visible until a reset — see the doc comment above).
      const { clientNonce, clientId } = newSendIdentity(OPTIMISTIC_ID_PREFIX);
      const wirePayload: NewMessagePayload = { ...payload, clientNonce };

      if (isDetachedFromLiveEdge(existing)) {
        return { ...(await rawSendMessage(wirePayload)), clientNonce };
      }

      const optimisticMessage: Message = {
        ...EMPTY_MESSAGE_FIELDS,
        ...wirePayload,
        authorId,
        id: clientId,
        clientId,
        sendStatus: "pending",
      };

      queryClient.setQueryData<MessagesInfiniteData>(queryKey, (old) =>
        prependMessageToInfinite(old, optimisticMessage),
      );

      inFlightClientIds.add(clientId);
      try {
        const result = await rawSendMessage(wirePayload);
        reconcileAfterSend(queryClient, queryKey, clientId, optimisticMessage, result);
        return result;
      } finally {
        inFlightClientIds.delete(clientId);
      }
    },
    [queryClient, queryKey, currentUser, rawSendMessage],
  );

  return { sendMessage, canSend };
}

/**
 * Builds the wire payload for a retry from an explicit field allowlist —
 * NOT destructure-and-spread of the cached `Message` — so a future
 * cache-only field added to `Message` (alongside `sendStatus`/`clientId`)
 * can't silently leak onto the wire just by existing on the object. Mirrors
 * the fields useMessageFileUpload's handleSendMessage builds for the
 * original (non-attachment) send.
 */
function buildRetryPayload(message: Message, sentAt: string, pendingAttachments: number): NewMessagePayload {
  return {
    ...(message.channelId ? { channelId: message.channelId } : {}),
    ...(message.directMessageGroupId ? { directMessageGroupId: message.directMessageGroupId } : {}),
    authorId: message.authorId,
    spans: message.spans,
    attachments: message.attachments,
    // Files still to upload for this message (utils/attachmentSend.ts).
    pendingAttachments,
    reactions: message.reactions,
    sentAt,
    // The same nonce as the first attempt: if that one reached the server after
    // all, this gets its message instead of creating a second.
    clientNonce: message.clientNonce,
    ...(message.replyToId ? { replyToId: message.replyToId } : {}),
  };
}

export interface UseOptimisticMessageRetryResult {
  /** Re-emits the message with the SAME clientId — never creates a duplicate row. */
  retry: () => Promise<void>;
  /** Removes the optimistic row (and any files it was going to upload). No API call — it was never persisted. */
  remove: () => void;
}

/**
 * Retry/delete actions for a 'pending'/'failed' optimistic message.
 *
 * Self-contained — called directly by the row that renders the message
 * (mirrors useMessageActions), so retry/delete don't need to be threaded
 * down as props through the container → VirtualMessageList chain.
 */
/**
 * Retry a failed optimistic message (the body of `useOptimisticMessageRetry`, for a caller that holds one sender for
 * a whole list instead of one hook per row): the SAME clientId, never a duplicate row. A retry slow mode holds
 * does nothing but hand the wait's line to `onHeld`.
 */
export async function retryOptimisticMessage(
  queryClient: QueryClient,
  rawSendMessage: ReturnType<typeof useSendMessage>["sendMessage"],
  message: Message,
  onHeld?: (line: string) => void,
): Promise<void> {
  const contextType = message.channelId ? VoiceSessionType.Channel : VoiceSessionType.Dm;
  const contextId = message.channelId || message.directMessageGroupId || "";
  const queryKey = messagesQueryKeyFor(contextType, contextId);
  const clientId = message.clientId;
  if (!clientId) return;
  // Slow mode: a retry waits too, leaving the failed row and its files untouched. Not one whose last attempt was
  // never answered: the server may have it, and checks the nonce before slow mode (as core).
  const held = isUnansweredSend(message.clientNonce) ? null : slowmodeWaitNow(message.channelId);
  if (held !== null) {
    onHeld?.(held);
    return;
  }
  // Guard: a retry already in flight for this clientId (e.g. double-clicked
  // Retry) no-ops rather than firing a second concurrent send.
  if (inFlightClientIds.has(clientId)) return;
  // Files of an encrypted chat go up first, then the message (utils/attachmentSend.ts)
  const encrypted = retryEncryptedSend(clientId, rawSendMessage);
  if (encrypted) {
    await encrypted;
    return;
  }

  const sentAt = new Date().toISOString();
  const retryPayload = buildRetryPayload(message, sentAt, pendingAttachmentCount(clientId));
  const optimisticMessage: Message = { ...message, sentAt, sendStatus: "pending" };

  queryClient.setQueryData<MessagesInfiniteData>(queryKey, (old) => markOptimisticPending(old, clientId));

  inFlightClientIds.add(clientId);
  try {
    const result = await whileSending(
      clientId,
      () => rawSendMessage(retryPayload),
      (sent) => sent.messageId,
    );
    const switched = switchEncryptedSend(clientId, rawSendMessage, result.error);
    if (switched) {
      await switched;
      return;
    }
    reconcileAfterSend(queryClient, queryKey, clientId, optimisticMessage, result);
    // A message with files: now that it exists, upload them.
    if (result.success && result.messageId && hasAttachmentSend(clientId)) {
      startAttachmentUploads(clientId, result.messageId, false);
    }
    if (isDeletedWhileSending(result.error)) discardAttachmentSend(clientId);
  } finally {
    inFlightClientIds.delete(clientId);
  }
}

/** Remove a failed optimistic message (and any files it was going to upload). No API call. */
export function removeOptimisticRow(queryClient: QueryClient, message: Message): void {
  const contextType = message.channelId ? VoiceSessionType.Channel : VoiceSessionType.Dm;
  const contextId = message.channelId || message.directMessageGroupId || "";
  const clientId = message.clientId;
  if (!clientId) return;
  discardAttachmentSend(clientId);
  if (message.directMessageGroupId && message.clientNonce) forgetDmSend(message.clientNonce);
  queryClient.setQueryData<MessagesInfiniteData>(messagesQueryKeyFor(contextType, contextId), (old) =>
    removeOptimisticMessage(old, clientId),
  );
}

export function useOptimisticMessageRetry(message: Message): UseOptimisticMessageRetryResult {
  const queryClient = useQueryClient();
  const contextType = message.channelId ? VoiceSessionType.Channel : VoiceSessionType.Dm;
  const { sendMessage: rawSendMessage } = useSendMessage(contextType);

  const retry = useCallback(
    () => retryOptimisticMessage(queryClient, rawSendMessage, message),
    [message, queryClient, rawSendMessage],
  );

  const remove = useCallback(() => removeOptimisticRow(queryClient, message), [message, queryClient]);

  return { retry, remove };
}
