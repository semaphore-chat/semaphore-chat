/**
 * The only way a screen writes to a DM. With the server's encrypted chats off
 * and nothing kept here it goes out at once, as ever; else it is handed to the
 * engine, or to the cases where none can run (e2ee/chat/withoutEngine.ts).
 *
 * While a message is unsent this remembers whether it was ever to go encrypted:
 * then it never goes readable.
 *
 * Headless: no UI imports. Never logs content.
 */
import { e2ee } from '@semaphore-chat/shared';
import type { Socket } from 'socket.io-client';
import { e2eeDrop, e2eeOpenChat, e2eeSend, getE2eeSnapshot, subscribeE2ee, type E2eeSnapshot } from '../../e2ee/device';
import { getE2eeNeed } from '../../e2ee/device/need';
import type { SendBlocked, SendRequest } from '../../e2ee/chat/outbox';
import { openMessages } from '../../e2ee/chat/opener';
import { openedOf } from '../../e2ee/chat/openedStore';
import { assertReadableDm, ChatEncryptedError, editDm as putDm, emitDm, postGroup, type PostReply } from '../../e2ee/chat/post';
import { leaveForGroup, leaveWhileOff, leaveWithoutEngine, type NoEngine, type ReadableLeave } from '../../e2ee/chat/withoutEngine';
import type { Seen } from '../../e2ee/rules';
import type { Message, Span } from '../../types/message.type';
import { randomUuid } from '../../utils/deviceId';
import { logger } from '../../utils/logger';
import { SendFailedError, SendUnansweredError, type SendResult } from '../../utils/sendAck';
import { getAccessTokenUserId } from '../../utils/tokenService';

/** How long a send waits to learn how it has to go. */
export const SETTLE_MS = 10_000;

export const COULD_NOT_SEND = "Couldn't send.";
export const CLIPS_NOT_ENCRYPTED = "Clips can't be shared to encrypted chats yet.";
const BLOCKED_TEXT: Partial<Record<SendBlocked['why'], string>> = {
  files: "Photos and files can't be sent in encrypted chats yet.",
  too_long: 'This message is too long for an encrypted chat.',
};

/** Not sent because the rules say so; the message stays. */
export class DmNotSentError extends SendFailedError {
  constructor(readonly blocked: SendBlocked | { readonly why: 'too_old' }) {
    super('E2EE_NOT_SENT', BLOCKED_TEXT[blocked.why as SendBlocked['why']] ?? COULD_NOT_SEND);
    this.name = 'DmNotSentError';
  }
}

/** The DM as the app knows it: the other member of two, or a group. */
export interface DmKind {
  readonly isGroup: boolean;
  readonly other: string | null;
}

let kindOf: (chat: string) => Promise<DmKind | null> = async () => null;

export function configureDmSend(lookup: ((chat: string) => Promise<DmKind | null>) | null): void {
  kindOf = lookup ?? (async () => null);
}

interface Unsent {
  readonly chat: string;
  readonly restarts: Seen['restarts'];
  bound: boolean;
}

const unsent = new Map<string, Unsent>();
let watching: (() => void) | null = null;

const viewOf = (): E2eeSnapshot => {
  const own = getE2eeSnapshot();
  return own.leader ?? own;
};

const encryptedNow = (chat: string) => {
  const view = viewOf().chats[chat];
  return !!view && (view.mode !== 'readable' || view.turning === 'on');
};

/** Whether the chat is, as far as this device knows, encrypted or turning so. */
export const isEncryptedChat = (chat: string | null | undefined): boolean => !!chat && encryptedNow(chat);

function watch(): void {
  watching ??= subscribeE2ee(() => {
    for (const one of unsent.values()) one.bound ||= encryptedNow(one.chat);
  });
}

/** Sign-out: nothing is remembered. */
export function clearDmSends(): void {
  unsent.clear();
  watching?.();
  watching = null;
}

/** An unsent message was deleted. */
export function forgetDmSend(nonce: string): void {
  if (unsent.delete(nonce)) e2eeDrop(nonce);
}

type Way = { readonly kind: 'off' } | { readonly kind: 'none'; readonly why: NoEngine } | { readonly kind: 'engine' };

function wayNow(): Way | null {
  const need = getE2eeNeed();
  if (need === 'none') return { kind: 'off' };
  if (need === 'unknown') return null;
  const own = getE2eeSnapshot();
  if (own.phase === 'follower' && !own.leader) return null;
  const view = viewOf();
  if (view.phase === 'off' || view.phase === 'starting') return null;
  if (view.phase === 'unreadable') return { kind: 'none', why: 'store' };
  if (view.why === 'no_web_locks') return { kind: 'none', why: 'no_locks' };
  return { kind: 'engine' };
}

/** Whether this browser can make the keys at all. */
async function ed25519(): Promise<boolean> {
  try {
    await crypto.subtle.generateKey('Ed25519', false, ['sign', 'verify']);
    return true;
  } catch {
    return false;
  }
}

/** How a write has to go, waiting until that is known. Null: it stayed unknown. */
function settle(): Promise<Way | null> {
  const now = wayNow();
  if (now) return Promise.resolve(now);
  return new Promise((resolve) => {
    const done = (way: Way | null) => {
      clearTimeout(timer);
      unsubscribe();
      resolve(way);
    };
    const unsubscribe = subscribeE2ee(() => {
      const way = wayNow();
      if (way) done(way);
    });
    const timer = setTimeout(() => {
      // An engine that never gets to start may be in a browser that can't make keys
      if (getE2eeNeed() !== 'engine' || viewOf().phase !== 'starting') done(null);
      else void ed25519().then((works) => done(works ? null : { kind: 'none', why: 'no_locks' }));
    }, SETTLE_MS);
  });
}

async function lookUp(chat: string): Promise<DmKind | null> {
  try {
    return await kindOf(chat);
  } catch (error) {
    logger.warn('[e2ee] the conversation could not be read', (error as Error)?.name);
    return null;
  }
}

const failed = (error: Error): SendResult => ({ success: false, error });
const couldNot = () => failed(new SendFailedError('E2EE_NOT_SENT', COULD_NOT_SEND));
const blocked = (why: ConstructorParameters<typeof DmNotSentError>[0]) => failed(new DmNotSentError(why));

/** What the composer, a retry and a send with files hand over: the socket's payload. */
export interface DmPayload {
  readonly directMessageGroupId?: string | null;
  readonly spans: readonly Span[];
  readonly replyToId?: string | null;
  readonly clientNonce?: string | null;
  readonly pendingAttachments?: number | null;
}

/**
 * Send a message of a DM. Where nothing needs a look, the socket event leaves
 * before this returns. Never rejects.
 */
export function sendDm(socket: Socket, payload: DmPayload): Promise<SendResult> {
  const nonce = payload.clientNonce || randomUuid();
  const known = unsent.get(nonce);
  if (getE2eeNeed() === 'none' && !known?.bound) return emitDm(leaveWhileOff(nonce), socket, payload);
  const chat = payload.directMessageGroupId ?? '';
  // What is on the screen as the message is written
  const drawn = viewOf().chats[chat]?.seen;
  const entry: Unsent = known ?? { chat, restarts: drawn?.restarts ?? {}, bound: false };
  entry.bound ||= !!drawn?.encrypted || encryptedNow(chat);
  unsent.set(nonce, entry);
  watch();
  return send(socket, { ...payload, clientNonce: nonce }, chat, nonce, entry, !!known).then((result) => {
    if (result.success) unsent.delete(nonce);
    return result;
  }, (error: unknown) => {
    logger.error('[e2ee] a send failed', (error as Error)?.name);
    return couldNot();
  });
}

async function send(
  socket: Socket,
  payload: DmPayload,
  chat: string,
  nonce: string,
  entry: Unsent,
  retry: boolean,
): Promise<SendResult> {
  const way = await settle();
  if (!way) return couldNot();
  if (way.kind === 'off') {
    return entry.bound ? couldNot() : emitDm(leaveWhileOff(nonce), socket, payload);
  }
  const kind = await lookUp(chat);
  const known = viewOf().chats[chat];
  // A chat this device knows is one of two, whatever it is said to be
  if (kind?.isGroup && !known) return postGroup(socket, payload);
  const me = getAccessTokenUserId();
  const other = kind?.isGroup ? known?.with : kind?.other;
  if (!me || !other || (known?.with && known.with !== other)) return couldNot();

  if (way.kind === 'none') {
    const answer = await leaveWithoutEngine(way.why, me, chat, nonce);
    if (!answer) return couldNot();
    if ('blocked' in answer) return blocked({ why: answer.blocked as 'too_old' });
    if (entry.bound) return couldNot();
    return emitDm(answer.leave, socket, payload);
  }

  const result = await ask({
    chat,
    with: other,
    id: nonce,
    spans: payload.spans,
    replyToId: payload.replyToId ?? null,
    pendingAttachments: payload.pendingAttachments ?? 0,
    seen: { encrypted: entry.bound || encryptedNow(chat), restarts: entry.restarts },
    retry,
    edit: null,
  });
  if (!result.ok) {
    entry.bound ||= result.encrypted;
    return failed(result.error);
  }
  const { message } = result;
  if (!message.sealed) return { success: true, messageId: message.id };
  const [row] = await openMessages(chat, [message as Message]);
  return { success: true, messageId: message.id, message: row };
}

type Asked =
  | { readonly ok: true; readonly message: Message }
  | { readonly ok: false; readonly error: Error; readonly encrypted: boolean; readonly stored?: { sealed: string; revision: number } };

/** The engine's answer as the app's errors. */
async function ask(request: SendRequest): Promise<Asked> {
  const answer = await e2eeSend(request);
  const refused = (error: Error, encrypted = false): Asked => ({ ok: false, error, encrypted });
  switch (answer?.type) {
    case 'sent':
      return { ok: true, message: answer.message as Message };
    case 'blocked':
      return refused(new DmNotSentError(answer.blocked), answer.encrypted);
    case 'post_failed':
      return refused(
        answer.status === null
          ? new SendUnansweredError(COULD_NOT_SEND)
          : new SendFailedError(answer.code ?? 'E2EE_NOT_SENT', COULD_NOT_SEND),
        answer.encrypted,
      );
    case 'conflict':
      return {
        ok: false,
        error: new SendFailedError('E2EE_REVISION_STALE', 'You changed this message on another device.'),
        encrypted: true,
        stored: { sealed: answer.sealed, revision: answer.revision },
      };
    // Nothing answered in time: it may be on its way
    case undefined:
      return refused(new SendUnansweredError(COULD_NOT_SEND));
    default:
      return refused(new SendFailedError('E2EE_NOT_SENT', COULD_NOT_SEND));
  }
}

export type DmEditResult =
  /** The row as it is now. */
  | { readonly type: 'saved'; readonly message: Message }
  /** `stored`: what another of my devices saved meanwhile. */
  | { readonly type: 'conflict'; readonly stored: Message; readonly error: Error }
  /** `error`: an Error, or the server's body of a refusal. */
  | { readonly type: 'failed'; readonly error: unknown };

/** Save an edit of a DM message. A sealed one goes sealed, or not at all. */
export async function editDm(input: {
  readonly message: Message;
  readonly spans: readonly Span[];
  readonly attachments: readonly string[];
}): Promise<DmEditResult> {
  const { message, spans, attachments } = input;
  const chat = message.directMessageGroupId!;
  const sealed = !!message.sealed || !!message.sealedState;
  const no = (error: unknown = new SendFailedError('E2EE_NOT_SENT', COULD_NOT_SEND)): DmEditResult => ({
    type: 'failed',
    error,
  });
  const readable = async (leave: ReadableLeave): Promise<DmEditResult> => {
    const reply: PostReply = await putDm(
      leave,
      { user: getAccessTokenUserId() ?? '', message: message.id },
      { kind: 'readable', spans, pendingAttachments: 0 },
      attachments,
    );
    return reply.ok
      ? { type: 'saved', message: reply.message as Message }
      : no(reply.body ?? new Error(COULD_NOT_SEND));
  };
  if (getE2eeNeed() === 'none') return sealed ? no() : readable(leaveWhileOff(message.id));
  const way = await settle();
  if (!way) return no();
  if (way.kind === 'off') return sealed ? no() : readable(leaveWhileOff(message.id));
  const kind = await lookUp(chat);
  const known = viewOf().chats[chat];
  if (kind?.isGroup && !known) return sealed ? no() : readable(leaveForGroup(message.id));
  const me = getAccessTokenUserId();
  const other = kind?.isGroup ? known?.with : kind?.other;
  if (!me || !other || (known?.with && known.with !== other)) return no();
  if (way.kind === 'none') {
    if (sealed) return no();
    const answer = await leaveWithoutEngine(way.why, me, chat, message.id);
    return answer && 'leave' in answer ? readable(answer.leave) : no();
  }
  if (sealed && message.sealedState?.state !== 'open') return no();
  if (!sealed && encryptedNow(chat)) return no(new DmNotSentError({ why: 'no_edit' }));
  const result = await ask({
    chat,
    with: other,
    id: randomUuid(),
    spans,
    replyToId: sealed ? message.replyToId : null,
    pendingAttachments: 0,
    seen: { encrypted: sealed, restarts: known?.seen.restarts ?? {} },
    retry: false,
    edit: {
      message: message.id,
      revision: message.revision ?? 0,
      sealed,
      attachments,
      files: openedOf(message.id)?.files as e2ee.MessageFileRef[] | undefined,
    },
  });
  if (result.ok) {
    if (!result.message.sealed) return { type: 'saved', message: result.message };
    const [row] = await openMessages(chat, [result.message]);
    return { type: 'saved', message: row };
  }
  if (result.stored) {
    const [stored] = await openMessages(chat, [
      { ...message, ...result.stored, spans: [], sealedState: undefined, pendingSealed: undefined },
    ]);
    return { type: 'conflict', stored, error: result.error };
  }
  return no(result.error);
}

/**
 * Before anything else than text goes into a DM (a file, a reaction, a clip):
 * throws `ChatEncryptedError` unless the chat is readable. Nothing to wait for
 * while encrypted chats are off here.
 */
export function guardDm(chat: string, message?: string): Promise<void> | void {
  if (getE2eeNeed() === 'none') return;
  return guard(chat, message);
}

async function guard(chat: string, message?: string): Promise<void> {
  const way = await settle();
  if (!way) throw new ChatEncryptedError(message);
  if (way.kind === 'off') return;
  const kind = await lookUp(chat);
  if (kind?.isGroup && !viewOf().chats[chat]) return;
  const me = getAccessTokenUserId();
  if (way.kind === 'none') {
    const answer = me ? await leaveWithoutEngine(way.why, me, chat, chat) : null;
    if (!answer || !('leave' in answer)) throw new ChatEncryptedError(message);
    return;
  }
  if (kind?.other) await checked(chat, kind.other);
  if (!viewOf().chats[chat] && viewOf().finishingUnknown) throw new ChatEncryptedError(message);
  assertReadableDm(viewOf().chats[chat], message);
}

/** The chat's records, read once on this connection; given up on after a while. */
function checked(chat: string, other: string): Promise<void> {
  if (viewOf().chats[chat]?.checked) return Promise.resolve();
  e2eeOpenChat(chat, other);
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      unsubscribe();
      resolve();
    };
    const unsubscribe = subscribeE2ee(() => {
      if (viewOf().chats[chat]?.checked) done();
    });
    const timer = setTimeout(done, SETTLE_MS);
  });
}
