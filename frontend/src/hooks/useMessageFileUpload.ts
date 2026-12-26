import { useCallback } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { VoiceSessionType } from "../contexts/VoiceContext";
import { useSendMessage } from "./useSendMessage";
import { useOptimisticSendMessage } from "./useOptimisticSendMessage";
import { useFileCache } from "../contexts/AvatarCacheContext";
import { describeError, sendMessageWithAttachments } from "../utils/attachmentSend";
import { isDetachedFromLiveEdge } from "../utils/messageCacheUpdaters";
import { findSavedByNonce, messagesQueryKeyFor, type MessagesInfiniteData } from "../utils/optimisticSend";
import { recordSlowmodeSavedSend } from "../data/slowmode";
import { isDeletedWhileSending, isQuoteTargetGone } from "../utils/sendAck";
import { beginComposerSend } from "./useComposerDraft";
import type { Span } from "../types/message.type";

interface UseMessageFileUploadOptions {
  contextType: VoiceSessionType;
  contextId: string;
  authorId: string;
  /**
   * Shows an error to the user (a failed upload or send). Injected so the hook
   * stays free of a notification UI; the shell passes a kit
   * toast. Required: a failed upload must always be told to the user.
   */
  onError: (message: string) => void;
}

/**
 * The composer's send for a channel or DM. Every send shows up at once as an
 * optimistic 'pending' row: text-only through useOptimisticSendMessage, and
 * with files through utils/attachmentSend.ts, which then uploads them in the
 * background with per-file progress, retry and remove (see there).
 *
 * Resolves once the server acked (or refused) the message — the composer
 * serializes sends on that — not when the uploads finish. Failures surface
 * inline: a failed send as the row's 'failed' state (Retry/Delete in
  * the row), a failed upload on that file's tile (plus a toast).
 */
export const useMessageFileUpload = ({ contextType, contextId, authorId, onError }: UseMessageFileUploadOptions) => {
  const queryClient = useQueryClient();
  const fileCache = useFileCache();
  const { sendMessage: rawSendMessage } = useSendMessage(contextType);
  const { sendMessage: sendOptimisticMessage } = useOptimisticSendMessage(contextType, contextId);

  const seedFileBlob = useCallback(
    (fileId: string, file: File) => {
      if (fileCache.hasBlob(fileId)) return;
      fileCache.setBlob(fileId, URL.createObjectURL(file));
    },
    [fileCache],
  );

  const draftKey = `${contextType === VoiceSessionType.Channel ? "channel" : "dm"}:${contextId}`;

  const handleSendMessage = async (messageContent: string, spans: Span[], files?: File[], replyToId?: string) => {
    const restore = beginComposerSend(draftKey);
    const msg = {
      ...(contextType === VoiceSessionType.Channel
        ? { channelId: contextId }
        : { directMessageGroupId: contextId }),
      authorId,
      spans,
      attachments: [],
      pendingAttachments: files?.length || 0,
      reactions: [],
      sentAt: new Date().toISOString(),
      ...(replyToId ? { replyToId } : {}),
    };

    // In a list detached from the live edge there is no optimistic row to show
    // a failure on: report it and put the text and files back into the
    // composer. A live-edge failure surfaces inline via the row's 'failed'
    // sendStatus (Retry/Delete, the files wait), with no extra toast.
    const queryKey = messagesQueryKeyFor(contextType, contextId);
    const detached = isDetachedFromLiveEdge(queryClient.getQueryData<MessagesInfiniteData>(queryKey));

    if (files && files.length > 0) {
      // Reports its own detached failure, through notifyError.
      const result = await sendMessageWithAttachments({
        runtime: {
          queryClient,
          contextType,
          contextId,
          notifyError: (message) => onError(message),
          seedFileBlob,
        },
        payload: msg,
        files,
        send: rawSendMessage,
      });
      if (detached && !result.success && !isDeletedWhileSending(result.error)) {
        restore(messageContent, files, isQuoteTargetGone(result.error) ? undefined : replyToId);
      }
      return;
    }

    const result = await sendOptimisticMessage(msg);
    if (!detached || result.success || isDeletedWhileSending(result.error)) return;
    const { clientNonce } = result;
    // An ack can time out for a message the server did save.
    const saved = clientNonce
      ? findSavedByNonce(queryClient.getQueryData<MessagesInfiniteData>(queryKey), clientNonce)
      : undefined;
    if (saved) {
      recordSlowmodeSavedSend(contextType === VoiceSessionType.Channel ? contextId : null, saved.sentAt, msg.sentAt);
      return;
    }
    onError(describeError(result.error, "Failed to send message"));
    restore(messageContent, [], isQuoteTargetGone(result.error) ? undefined : replyToId);
  };

  return { handleSendMessage };
};
