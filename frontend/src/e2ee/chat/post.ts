/**
 * The only file that writes to a DM: the socket event, the routes to send and
 * edit, and the check before anything else that goes into a DM. Each write
 * takes a leave, from the gate (`Release`) or for where no gate runs
 * (`ReadableLeave`), and whether it goes sealed is the leave's to say.
 *
 * Never logged: content.
 */
import { ClientEvents } from '@semaphore-chat/shared';
import type { Socket } from 'socket.io-client';
import { messagesControllerCreateDirectMessage, messagesControllerUpdate } from '../../api-client/sdk.gen';
import type { CreateMessageSpanDto, MessageDto, UpdateMessageDto } from '../../api-client/types.gen';
import type { Span } from '../../types/message.type';
import { logger } from '../../utils/logger';
import { emitSend, SocketNotConnectedError, waitForConnection, type SendResult } from '../../utils/sendAck';
import { getAccessTokenUserId } from '../../utils/tokenService';
import { getE2eeSnapshot } from '../device';
import type { Release } from '../rules';
import { ReadableLeave } from './withoutEngine';

/** How long a send over REST may take, as the socket's ack. */
export const POST_MS = 10_000;

export type DmBody =
  | { readonly kind: 'readable'; readonly spans: readonly Span[]; readonly pendingAttachments: number }
  | { readonly kind: 'sealed'; readonly bytes: string };

export type PostReply =
  | { readonly ok: true; readonly message: MessageDto }
  | {
      readonly ok: false;
      readonly status: number | null;
      readonly code: string | null;
      readonly body: unknown;
      readonly retryAfterMs: number | null;
    };

/** Something else than text was about to go into a chat that is, or may be, encrypted. */
export class ChatEncryptedError extends Error {
  constructor(message = "Photos and files can't be sent in encrypted chats yet.") {
    super(message);
    this.name = 'ChatEncryptedError';
  }
}

const unanswered: PostReply = { ok: false, status: null, code: null, body: null, retryAfterMs: null };

/** Whether what a leave allows is what is about to be written. */
function writePayload(leave: Release | ReadableLeave, body: DmBody): DmBody {
  const sealed = !(leave instanceof ReadableLeave) && leave.key() !== null;
  if (sealed !== (body.kind === 'sealed')) throw new TypeError('this leave is for another kind of message');
  return body;
}

type SdkResult = { data?: unknown; error?: unknown; response?: Response };

/** `user` is whose chat it is: nothing is written with the token of another account. Null: as whoever is signed in. */
async function rest(user: string | null, send: (signal: AbortSignal) => Promise<SdkResult>): Promise<PostReply> {
  if (user !== null && getAccessTokenUserId() !== user) return unanswered;
  try {
    const { data, error, response } = await send(AbortSignal.timeout(POST_MS));
    if (response?.ok) return { ok: true, message: data as MessageDto };
    const code = (error as { errorCode?: unknown } | undefined)?.errorCode;
    const after = Number(
      response?.headers.get('retry-after') ??
        response?.headers.get('retry-after-short') ??
        response?.headers.get('retry-after-medium') ??
        response?.headers.get('retry-after-long') ??
        NaN,
    );
    return {
      ok: false,
      status: response?.status ?? null,
      code: typeof code === 'string' ? code : null,
      body: error ?? null,
      retryAfterMs: Number.isFinite(after) ? after * 1000 : null,
    };
  } catch (error) {
    logger.warn('[e2ee] a message could not be posted', (error as Error)?.name);
    return unanswered;
  }
}

const spanDtos = (spans: readonly Span[]) => spans as unknown as CreateMessageSpanDto[];

/** A new message, over REST. The request leaves before this returns. */
export function postDm(
  leave: Release | ReadableLeave,
  to: { readonly user: string; readonly chat: string; readonly replyToId: string | null },
  body: DmBody,
): Promise<PostReply> {
  const payload = writePayload(leave, body);
  const id = leave instanceof ReadableLeave ? leave.message : leave.message();
  const quote = to.replyToId === null ? {} : { replyToId: to.replyToId };
  return rest(to.user, (signal) =>
    messagesControllerCreateDirectMessage({
      body: {
        directMessageGroupId: to.chat,
        clientNonce: id,
        ...quote,
        ...(payload.kind === 'sealed'
          ? // A sealed message has no readable fields
            ({ sealed: payload.bytes } as { sealed: string; spans: CreateMessageSpanDto[]; attachments: string[] })
          : { spans: spanDtos(payload.spans), attachments: [], pendingAttachments: payload.pendingAttachments }),
      },
      signal,
    }),
  );
}

/** The new bytes, or the new spans, of a message. `body` takes `pendingAttachments` as no edit does. */
export function editDm(
  leave: Release | ReadableLeave,
  target: { readonly user: string; readonly message: string },
  body: DmBody,
  attachments?: readonly string[],
): Promise<PostReply> {
  const payload = writePayload(leave, body);
  const update: UpdateMessageDto =
    payload.kind === 'sealed'
      ? { sealed: payload.bytes }
      : { spans: spanDtos(payload.spans), ...(attachments ? { attachments: [...attachments] } : {}) };
  // Where no gate runs, the edit goes as any request of the app does
  return rest(leave instanceof ReadableLeave ? null : target.user, (signal) =>
    messagesControllerUpdate({ path: { id: target.message }, body: update, signal }),
  );
}

/** The socket's send, waiting a moment for a connection that dropped. */
async function overSocket(socket: Socket, payload: object): Promise<SendResult> {
  const waiting = waitForConnection(socket, 5000);
  if (waiting !== null && !(await waiting)) {
    const error = new SocketNotConnectedError();
    logger.error('[sendDm] Reconnection timed out');
    return { success: false, error };
  }
  return emitSend(socket, ClientEvents.SEND_DM, payload);
}

/** A readable message where no gate runs: the socket event, exactly as the app always sent it. */
export function emitDm(leave: ReadableLeave, socket: Socket, payload: object): Promise<SendResult> {
  if (!(leave instanceof ReadableLeave)) throw new TypeError('a leave is needed');
  return overSocket(socket, payload);
}

/** A group's message. A chat this device knows as a DM of two is not a group, whatever anyone says. */
export function postGroup(socket: Socket, payload: { readonly directMessageGroupId?: string | null }): Promise<SendResult> {
  const snapshot = getE2eeSnapshot();
  const chat = payload.directMessageGroupId ?? '';
  if (chat in (snapshot.leader ?? snapshot).chats) {
    return Promise.resolve({ success: false, error: new ChatEncryptedError("Couldn't send.") });
  }
  return overSocket(socket, payload);
}

/** Throws unless the chat is, as far as this device knows, plainly readable. */
export function assertReadableDm(chat: string, message?: string): void {
  const own = getE2eeSnapshot();
  const view = (own.leader ?? own).chats[chat];
  if (!view) return;
  if (view.mode !== 'readable' || view.turning === 'on' || view.finishing) throw new ChatEncryptedError(message);
}
