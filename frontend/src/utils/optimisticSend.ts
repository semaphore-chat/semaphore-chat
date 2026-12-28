/**
 * Cache plumbing shared by the optimistic senders: text messages
 * (hooks/useOptimisticSendMessage.ts) and messages with attachments
 * (utils/attachmentSend.ts).
 */
import type { QueryClient } from "@tanstack/react-query";
import { VoiceSessionType } from "../contexts/VoiceContext";
import { channelMessagesQueryKey, dmMessagesQueryKey } from "./messageQueryKeys";
import {
  findMessageInInfinite,
  markOptimisticFailed,
  removeOptimisticMessage,
  replaceOptimisticMessage,
  OPTIMISTIC_ID_PREFIX,
} from "./messageCacheUpdaters";
import type { MessagesInfiniteData } from "./messageCacheUpdaters";
import { describeSendFailure, isDeletedWhileSending } from "./sendAck";
import type { Message } from "../types/message.type";
import type { MessageContext, SendMessageResult } from "../hooks/useSendMessage";
import { recordSlowmodeSavedSend } from "../data/slowmode";
import { mergeRow } from "../e2ee/chat/rows";

export type { MessagesInfiniteData };
export type MessageQueryKey =
  | ReturnType<typeof channelMessagesQueryKey>
  | ReturnType<typeof dmMessagesQueryKey>;

export function messagesQueryKeyFor(contextType: MessageContext, contextId: string): MessageQueryKey {
  return contextType === VoiceSessionType.Channel
    ? channelMessagesQueryKey(contextId)
    : dmMessagesQueryKey(contextId);
}

/**
 * Module-level in-flight guard (fix round 1, Important 3): prevents a
 * second submit for the SAME optimistic row's clientId from racing a send
 * that's already outstanding — e.g. a double-clicked Retry button, or Retry
 * firing while the original send is still in flight. Consulted by every
 * sender and retry so they see each other's in-flight state (retry runs in a
 * different hook instance than the composer's send).
 *
 * This does NOT prevent multiple DIFFERENT optimistic rows from being in
 * flight concurrently for the same author (composer send + a retry of an
 * older failed row, or two sequential composer sends) — that's expected
 * and handled by the clientNonce each row's echo carries, in
 * `prependOrReconcileOptimistic`, not by this guard.
 *
 * Module-level (not component/hook-instance state) because it must be
 * shared across every hook instance that could touch the same clientId.
 */
export const inFlightClientIds = new Set<string>();

/** The server's copy of the send with this nonce, if the loaded list has it (its optimistic row doesn't count). */
export function findSavedByNonce(
  data: MessagesInfiniteData | undefined,
  clientNonce: string,
): Message | undefined {
  return data?.pages
    .flatMap((page) => page.messages)
    .find((m) => m.clientNonce === clientNonce && !m.id.startsWith(OPTIMISTIC_ID_PREFIX));
}

/**
 * Applies the outcome of a (re)send to the cache.
 *
 * Ack always wins cleanup — this runs regardless of WS-echo timing:
 * - success + the real id is already in the cache (the echo beat the ack):
 *   the optimistic row is now redundant, just remove it.
 * - success + the real id is NOT in the cache yet (ack beat the echo):
 *   promote the optimistic row in place to the real id (best-effort — we
 *   only have `messageId` from the ack, not the full enriched message, so
 *   this keeps our own locally-known content). `clientId` is intentionally
 *   KEPT (not cleared) on the promoted row so it keeps a stable React key
 *   across the id swap (see VirtualMessageList's row keying). When the echo
 *   arrives after, `prependOrReconcileOptimistic`'s id-match branch now
 *   MERGES the echo into this row instead of no-op'ing on the id-already-
 *   present check — so any richer content the echo carries (e.g. a resolved
 *   `replyTo`) still lands (fix round 1; previously permanently dropped).
 * - failure: mark 'failed' for the retry/delete UI, with the reason.
 * - the message was deleted before we heard it was sent: drop the row, since
 *   there's nothing to retry.
 *
 * This is a no-op against a clientId that's already gone (the echo-first
 * case above already reconciled it via `prependOrReconcileOptimistic`).
 */
export function reconcileAfterSend(
  queryClient: QueryClient,
  queryKey: MessageQueryKey,
  clientId: string,
  optimisticMessage: Message,
  result: SendMessageResult,
): void {
  // A lost answer for a message the server did save still starts the slow-mode wait.
  const { channelId, clientNonce, sentAt } = optimisticMessage;
  if (!result.success && clientNonce) {
    const saved = findSavedByNonce(queryClient.getQueryData<MessagesInfiniteData>(queryKey), clientNonce);
    if (saved) recordSlowmodeSavedSend(channelId, saved.sentAt, sentAt);
  }
  queryClient.setQueryData<MessagesInfiniteData>(queryKey, (typedOld) => {
    if (result.success && result.messageId) {
      const echoAlreadyInserted = !!findMessageInInfinite(typedOld, result.messageId);
      if (echoAlreadyInserted) {
        return removeOptimisticMessage(typedOld, clientId);
      }
      // An encrypted chat's send brings the stored row, opened
      const stored = result.message ? mergeRow(optimisticMessage, result.message) : optimisticMessage;
      const promoted: Message = {
        ...stored,
        id: result.messageId,
        clientId,
        sendStatus: undefined,
      };
      return replaceOptimisticMessage(typedOld, clientId, promoted);
    }
    if (isDeletedWhileSending(result.error)) {
      return removeOptimisticMessage(typedOld, clientId);
    }
    const blocked = (result.error as { blocked?: Message['sendBlocked'] } | undefined)?.blocked;
    return markOptimisticFailed(typedOld, clientId, describeSendFailure(result.error), blocked);
  });
}
