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
import {
  messagesControllerCreateDirectMessage,
  messagesControllerSetSealedReaction,
  messagesControllerUpdate,
} from '../../api-client/sdk.gen';
import type { CreateMessageSpanDto, MessageDto, UpdateMessageDto } from '../../api-client/types.gen';
import type { Span } from '../../types/message.type';
import { logger } from '../../utils/logger';
import { FILE_CHAT_ENCRYPTED } from '../../data/chat/encryptionWords';
import { emitSend, type SendResult } from '../../utils/sendAck';
import { getAccessTokenUserId } from '../../utils/tokenService';
import type { ChatView } from '../device/snapshot';
import type { Release } from '../rules';
import { ReadableLeave } from './withoutEngine';

/** How long a send over REST may take, as the socket's ack. */
export const POST_MS = 10_000;

export type DmBody =
  | { readonly kind: 'readable'; readonly spans: readonly Span[]; readonly pendingAttachments: number }
  /** `attachments`: the ids of a new message's encrypted uploads, which the post takes. */
  | { readonly kind: 'sealed'; readonly bytes: string; readonly attachments?: readonly string[] };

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
  constructor(message = FILE_CHAT_ENCRYPTED) {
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

/**
 * `user` is whose chat it is: nothing is written with the token of another account. Null, where no
 * gate runs: as whoever is signed in, and with no time limit, as any request of the app.
 */
async function rest(
  user: string | null,
  send: (signal: AbortSignal | undefined) => Promise<SdkResult>,
): Promise<PostReply> {
  if (user !== null && getAccessTokenUserId() !== user) return unanswered;
  try {
    const { data, error, response } = await send(user === null ? undefined : AbortSignal.timeout(POST_MS));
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
          ? // A sealed message has no readable fields; its files are named by id alone
            ({ sealed: payload.bytes, ...(payload.attachments ? { attachments: [...payload.attachments] } : {}) } as {
              sealed: string;
              spans: CreateMessageSpanDto[];
              attachments: string[];
            })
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
  return rest(leave instanceof ReadableLeave ? null : target.user, (signal) =>
    messagesControllerUpdate({ path: { id: target.message }, body: update, signal }),
  );
}

/** My whole sealed set of reactions on a message, in place of the one stored. */
export function putReaction(
  leave: Release,
  target: { readonly user: string; readonly message: string },
  body: DmBody,
): Promise<PostReply> {
  const payload = writePayload(leave, body);
  if (payload.kind !== 'sealed') throw new TypeError('a reaction set goes sealed');
  return rest(target.user, (signal) =>
    messagesControllerSetSealedReaction({ path: { id: target.message }, body: { sealed: payload.bytes }, signal }),
  );
}

/**
 * A readable message where no gate runs: the socket event, exactly as the app always sent it. The
 * event leaves before this returns. The caller waits for a connection before it decides, so
 * nothing lies in the socket's buffer while the answer could change.
 */
export function emitDm(leave: ReadableLeave, socket: Socket, payload: object): Promise<SendResult> {
  if (!(leave instanceof ReadableLeave)) throw new TypeError('a leave is needed');
  return emitSend(socket, ClientEvents.SEND_DM, payload);
}

/** A group's message. The caller knows it for a group: a chat of two the device holds is never one. */
export function postGroup(socket: Socket, payload: object): Promise<SendResult> {
  return emitSend(socket, ClientEvents.SEND_DM, payload);
}

/** Throws unless the chat is, as far as this device knows, plainly readable. */
export function assertReadableDm(view: ChatView | undefined, message?: string): void {
  if (!view) return;
  if (view.mode !== 'readable' || view.turning === 'on' || view.finishing) throw new ChatEncryptedError(message);
}
