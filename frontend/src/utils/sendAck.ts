/**
 * Sending over the socket and reading the answer. Clients connect with
 * `auth.protocol` (socketSingleton.ts), so the server answers with a
 * SendAck and a failure arrives at once. The timeout covers no answer at all.
 */
import type { Socket } from "socket.io-client";
import { ErrorCode, type SendAck } from "@semaphore-chat/shared";
import type { Message } from "../types/message.type";
import { randomUuid } from "./deviceId";
import { logger } from "./logger";

export const SEND_ACK_TIMEOUT_MS = 10000;

/** No connection to send over. */
export class SocketNotConnectedError extends Error {
  constructor() {
    super("Socket not connected. Please check your connection and try again.");
    this.name = "SocketNotConnectedError";
  }
}

export interface SendResult {
  success: boolean;
  messageId?: string;
  error?: Error;
  /** The stored message, where the answer brought it (an encrypted chat's send). */
  message?: Message;
}

/** No answer at all: the server may hold the message since that attempt. */
export class SendUnansweredError extends Error {}

/** A send the server refused. `message` is the server's, for people to read. */
export class SendFailedError extends Error {
  constructor(
    readonly errorCode: ErrorCode | string,
    message: string,
    /** How long until the same request can succeed (a slow-mode refusal carries the time left). */
    readonly retryAfterMs?: number,
  ) {
    super(message);
    this.name = "SendFailedError";
  }
}

export function readSendAck(ack: SendAck): SendResult {
  if (ack.ok) return { success: true, messageId: ack.messageId };
  const { errorCode, message, retryAfterMs } = ack.error;
  return { success: false, error: new SendFailedError(errorCode, message, retryAfterMs) };
}

/** Null while connected (nothing to wait for); else whether it connects within `timeoutMs`. */
export function waitForConnection(socket: Socket, timeoutMs: number): Promise<boolean> | null {
  if (socket.connected) return null;
  logger.warn("[send] Socket disconnected, waiting for reconnection...");
  return new Promise((resolve) => {
    const timeout = setTimeout(() => {
      socket.off('connect', onConnect);
      resolve(false);
    }, timeoutMs);
    const onConnect = () => {
      clearTimeout(timeout);
      resolve(true);
    };
    socket.once('connect', onConnect);
  });
}

/** Emits a send and resolves with its outcome. Never rejects. */
export function emitSend(
  socket: Socket,
  event: string,
  payload: unknown,
): Promise<SendResult> {
  return new Promise((resolve) => {
    let settled = false;
    const timeoutId = setTimeout(() => {
      if (settled) return;
      settled = true;
      resolve({
        success: false,
        error: new SendUnansweredError("Message send timed out. Please try again."),
      });
    }, SEND_ACK_TIMEOUT_MS);

    socket.emit(event, payload, (ack: SendAck) => {
      if (settled) return;
      settled = true;
      clearTimeout(timeoutId);
      resolve(readSendAck(ack));
    });
  });
}

/** What to tell the sender. Generic refusals read badly as the server words them. */
export function describeSendFailure(error: Error | undefined): string {
  if (error instanceof SendFailedError) {
    switch (error.errorCode) {
      case ErrorCode.FORBIDDEN:
        return "You can't send messages here";
      // A DM the server refuses for a block: who blocked whom is never said (Discord's wording; #1259).
      case ErrorCode.DM_BLOCKED:
        return "Your message could not be delivered.";
      case ErrorCode.VALIDATION_FAILED:
      case ErrorCode.INTERNAL:
      case ErrorCode.UNKNOWN:
        return "Failed to send";
      default:
        return error.message || "Failed to send";
    }
  }
  return "Failed to send";
}

/** The message was deleted before the sender heard it was sent: nothing to retry. */
export function isDeletedWhileSending(error: Error | undefined): boolean {
  return (
    error instanceof SendFailedError &&
    error.errorCode === ErrorCode.MESSAGE_DELETED
  );
}

/** The message replied to is gone: a resend must not quote it again. */
export function isQuoteTargetGone(error: Error | undefined): boolean {
  return (
    error instanceof SendFailedError &&
    error.errorCode === ErrorCode.QUOTE_NOT_FOUND
  );
}

/**
 * A new send's identity: the nonce the server echoes, and the optimistic row's
 * id. A retry reuses both, which is what makes it safe.
 */
export function newSendIdentity(prefix: string) {
  const clientNonce = randomUuid();
  return { clientNonce, clientId: `${prefix}${clientNonce}` };
}
