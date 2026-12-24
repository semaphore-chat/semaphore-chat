import { useState, useCallback, useEffect, useRef } from "react";
import { useComposerReplyRestore } from "../../hooks/useComposerDraft";
import type { Message } from "../../types/message.type";
import { VoiceSessionType } from "../../contexts/VoiceContext";

export interface UseReplyAndEditOptions {
  contextType: VoiceSessionType;
  contextId: string;
}

export interface UseReplyAndEditResult {
  /** The message being quote-replied to, or null. */
  replyToMessage: Message | null;
  handleQuoteReply: (message: Message) => void;
  handleCancelReply: () => void;
}

/** A conversation's quote-reply state. */
export function useReplyAndEdit({
  contextType,
  contextId,
}: UseReplyAndEditOptions): UseReplyAndEditResult {
  // Quote reply state — reset when navigating to a different channel/DM
  const [replyToMessage, setReplyToMessage] = useState<Message | null>(null);
  useEffect(() => {
    setReplyToMessage(null);
  }, [contextId, contextType]);
  // Every message replied to, so a failed send can bring its target back (#1420).
  const quotedRef = useRef(new Map<string, Message>());
  const handleQuoteReply = useCallback((message: Message) => {
    quotedRef.current.set(message.id, message);
    setReplyToMessage(message);
  }, []);
  const handleCancelReply = useCallback(() => {
    setReplyToMessage(null);
  }, []);
  // A target picked since the send stays.
  const restoreReply = useCallback((replyToId: string) => {
    setReplyToMessage((current) => current ?? quotedRef.current.get(replyToId) ?? null);
  }, []);
  useComposerReplyRestore(`${contextType === VoiceSessionType.Channel ? "channel" : "dm"}:${contextId}`, restoreReply);

  return {
    replyToMessage,
    handleQuoteReply,
    handleCancelReply,
  };
}
