import { useContext, useCallback } from "react";
import { VoiceSessionType } from "../contexts/VoiceContext";
import { logger } from "../utils/logger";
import { SocketContext } from "../utils/SocketContext";
import { ClientEvents, type e2ee } from '@semaphore-chat/shared';
import type { Message } from "../types/message.type";
import { emitSend, SocketNotConnectedError, waitForConnection, type SendResult } from "../utils/sendAck";
import { sendDm } from "../data/chat/dmSend";
import { beginSlowmodeSend } from "../data/slowmode";

// What a send starts from: what the message says, plus what an optimistic row
// shows until the server answers. sendStatus/clientId are cache-local fields
// (see types/message.type.ts) and must never be part of an outgoing socket
// payload, so they aren't here.
export type NewMessagePayload = Pick<Message, "authorId" | "spans" | "attachments" | "reactions" | "sentAt"> & {
  channelId?: string | null;
  directMessageGroupId?: string | null;
  pendingAttachments?: number | null;
  replyToId?: string | null;
  clientNonce?: string | null;
  /** DMs only: files already uploaded encrypted. `sendDm` seals them; they are on no socket event. */
  files?: readonly e2ee.MessageFileRef[];
};

export type MessageContext = VoiceSessionType;

export { SocketNotConnectedError };

/** Result of sending a message. */
export type SendMessageResult = SendResult;

/**
 * Unified hook for sending messages in both channels and DMs
 * @param contextType - 'channel' or 'dm'
 * @param callback - Optional callback that receives the messageId after server creates it
 * @returns sendMessage function that returns a Promise with the result
 */
export function useSendMessage(
  contextType: MessageContext,
  callback?: (messageId: string) => void
) {
  const { socket, isConnected } = useContext(SocketContext);

  const sendMessage = useCallback(
    (payload: NewMessagePayload): Promise<SendMessageResult> => {
      return new Promise((resolve) => {
        if (!socket) {
          const error = new SocketNotConnectedError();
          logger.error("[useSendMessage]", error.message);
          resolve({ success: false, error });
          return;
        }

        // A channel send holds its channel until the server answers; a DM never has slow mode.
        const channelId = contextType === VoiceSessionType.Channel ? (payload.channelId ?? null) : null;
        const recordSlowmode = beginSlowmodeSend(channelId, payload.clientNonce);
        const settle = (result: SendMessageResult): SendMessageResult => {
          recordSlowmode(result);
          return result;
        };

        const answered = (result: SendMessageResult) => {
          if (result.success && result.messageId) callback?.(result.messageId);
          resolve(settle(result));
        };

        // A DM goes one way, and only that one
        if (contextType !== VoiceSessionType.Channel) {
          const wirePayload = { ...payload, attachments: payload.attachments.map((file) => file.id) };
          void sendDm(socket, wirePayload).then(answered);
          return;
        }

        const doSend = () => {
          // The context type determines the event and implies which context id
          // the payload carries (callers build the payload for the same context
          // they pass as contextType).
          const wirePayload = { ...payload, attachments: payload.attachments.map((file) => file.id) };
          void emitSend(socket, ClientEvents.SEND_MESSAGE, wirePayload).then(answered);
        };

        const waiting = waitForConnection(socket, 5000);
        if (waiting !== null) {
          // Wait for reconnection before failing
          void waiting.then((connected) => {
            if (!connected) {
              const error = new SocketNotConnectedError();
              logger.error("[useSendMessage] Reconnection timed out");
              resolve(settle({ success: false, error }));
              return;
            }
            doSend();
          });
          return;
        }

        doSend();
      });
    },
    [socket, contextType, callback]
  );

  /**
   * Check if sending is possible (socket is connected)
   */
  const canSend = isConnected;

  return { sendMessage, canSend };
}
