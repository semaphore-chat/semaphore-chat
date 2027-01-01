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
import type { Socket } from 'socket.io-client';
import {
  e2eeDrop,
  e2eeOpenChat,
  e2eeReact,
  e2eeSend,
  getE2eeSnapshot,
  subscribeE2ee,
  type E2eeSnapshot,
} from '../../e2ee/device';
import { getE2eeNeed } from '../../e2ee/device/need';
import type { e2ee } from '@semaphore-chat/shared';
import type { SendBlocked, SendRequest } from '../../e2ee/chat/outbox';
import { openMessages } from '../../e2ee/chat/opener';
import { dropSet, keepSet, openedOf, setOf } from '../../e2ee/chat/openedStore';
import { applyChange, mergeSets, withoutPending, withoutSet, withPending } from '../../e2ee/chat/reactions';
import { assertReadableDm, ChatEncryptedError, editDm as putDm, emitDm, postGroup, type PostReply } from '../../e2ee/chat/post';
import { leaveForGroup, leaveWhileOff, leaveWithoutEngine, type NoEngine, type ReadableLeave } from '../../e2ee/chat/withoutEngine';
import type { Seen } from '../../e2ee/rules';
import type { Message, OpenedReactions, Reaction, Span } from '../../types/message.type';
import {
  CANT_REACT,
  RELOAD_FOR_FILES,
  RELOAD_FOR_REACTIONS,
  RELOAD_TO_SAVE,
  TOO_MANY_REACTIONS,
} from './encryptionWords';
import { randomUuid } from '../../utils/deviceId';
import { logger } from '../../utils/logger';
import {
  SendFailedError,
  SendUnansweredError,
  SocketNotConnectedError,
  waitForConnection,
  type SendResult,
} from '../../utils/sendAck';
import { getAccessTokenUserId } from '../../utils/tokenService';

/** How long a send waits to learn how it has to go, and then who it is to. */
export const SETTLE_MS = 10_000;
/** How often the settings are asked for again while something waits for them. */
export const ASK_MS = 3_000;

export const COULD_NOT_SEND = "Couldn't send.";
export const CLIPS_NOT_ENCRYPTED = "Clips can't be shared to encrypted chats yet.";
const BLOCKED_TEXT: Partial<Record<SendBlocked['why'], string>> = {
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
  /** The one other member, where there is exactly one. */
  readonly other: string | null;
  /** How many other members there are, where known. */
  readonly others?: number;
}

let kindOf: (chat: string) => Promise<DmKind | null> = async () => null;
let askSettings = (): void => {};

/** `ask`: fetch the server's settings again, if they never came. */
export function configureDmSend(
  lookup: ((chat: string) => Promise<DmKind | null>) | null,
  ask: () => void = () => {},
): void {
  kindOf = lookup ?? (async () => null);
  askSettings = ask;
}

interface Unsent {
  readonly chat: string;
  readonly restarts: Seen['restarts'];
  bound: boolean;
  /** It was handed over once: the next time is a retry. */
  tried: boolean;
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

/**
 * Whether a message written to this DM now has to go sealed, as far as this device knows: null where not,
 * `turning_on` where nothing of it may leave before encryption is on. Null says nothing of the chat being readable:
 * only `guardDm` does.
 */
export function sealingNow(chat: string): 'sealed' | 'turning_on' | null {
  if (getE2eeNeed() === 'none') return null;
  const view = viewOf().chats[chat];
  if (view?.mode === 'readable' && view.turning === 'on') return 'turning_on';
  return encryptedNow(chat) ? 'sealed' : null;
}

function watch(): void {
  watching ??= subscribeE2ee(() => {
    for (const one of unsent.values()) one.bound ||= encryptedNow(one.chat);
  });
}

/**
 * Send was pressed on a message that goes encrypted and whose files go first: what is on the screen now is what the
 * person saw, however long the files take. Only the first call of a message counts.
 */
export function noteDmSend(chat: string, nonce: string): void {
  const known = unsent.get(nonce);
  if (known) known.bound = true;
  else unsent.set(nonce, { chat, restarts: viewOf().chats[chat]?.seen.restarts ?? {}, bound: true, tried: false });
  watch();
}

/**
 * Calls `then` once the chat has to go sealed (or is being turned so), also where it already does. Returns the way to
 * stop watching.
 */
export function watchSealing(chat: string, then: () => void): () => void {
  const look = () => {
    if (sealingNow(chat) !== null) then();
  };
  const stop = subscribeE2ee(look);
  look();
  return stop;
}

/** Whether this browser can seal a message, as far as is known now or can be learned. */
export function canSeal(): true | Promise<boolean> {
  if (wayNow()?.kind === 'engine') return true;
  return settle().then((way) => way?.kind === 'engine');
}

/** Counts sign-outs: what waits across one is not sent. */
let session = 0;

/** Who is writing now; false once that is another account, or nobody. */
function writer(): () => boolean {
  const user = getAccessTokenUserId();
  const began = session;
  return () => session === began && getAccessTokenUserId() === user;
}

/** Sign-out: nothing is remembered. */
export function clearDmSends(): void {
  session += 1;
  unsent.clear();
  reacting.clear();
  watching?.();
  watching = null;
}

/**
 * "Send" under an unsent message whose chat was started over: the one person the row named is accepted, at the
 * count of restarts the row was drawn with. A newer restart, or another person's, blocks it again. It stays a
 * message that never goes readable.
 */
export function acceptRestarts(nonce: string, user: string, count: number): void {
  const entry = unsent.get(nonce);
  if (!entry) return;
  unsent.set(nonce, { ...entry, restarts: { ...entry.restarts, [user]: count } });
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
    const ask = () => {
      if (getE2eeNeed() === 'unknown') askSettings();
    };
    ask();
    const asking = setInterval(ask, ASK_MS);
    const done = (way: Way | null) => {
      clearInterval(asking);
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

/** How long the DM list is waited for where the device already says who the chat is with. */
const COMPARE_MS = 1_000;

/** Null: the conversation could not be read in time. */
async function lookUp(chat: string, limit = SETTLE_MS): Promise<DmKind | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((resolve) => {
    timer = setTimeout(() => resolve(null), limit);
  });
  try {
    return await Promise.race([kindOf(chat), late]);
  } catch (error) {
    logger.warn('[e2ee] the conversation could not be read', (error as Error)?.name);
    return null;
  } finally {
    clearTimeout(timer);
  }
}

type To = { readonly group: true } | { readonly group: false; readonly other: string };

/**
 * Who a write to this DM reaches. For a chat this device knows, the device says, and the DM list,
 * which the screen shows, has to name the same person if it can be read. Else the server says, and
 * its "group" is taken where this device could know the chat, or where two or more others are in
 * it, whom the screen shows. Null: nobody said, or the two differ.
 */
async function reaches(chat: string, way: Way): Promise<To | null> {
  const held = () => viewOf().chats[chat]?.with;
  const kind = await lookUp(chat, held() ? COMPARE_MS : SETTLE_MS);
  const now = held();
  if (now) return kind && !kind.isGroup && kind.other !== now ? null : { group: false, other: now };
  if (!kind) return null;
  if (kind.isGroup && !viewOf().chats[chat]) {
    const doubt = way.kind === 'none' || viewOf().finishingUnknown;
    if (!doubt || (kind.others ?? 0) >= 2) return { group: true };
  }
  return kind.other ? { group: false, other: kind.other } : null;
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
  /**
   * Files already uploaded encrypted. Present, even empty, means the message was to go encrypted: it then never
   * goes readable.
   */
  readonly files?: readonly e2ee.MessageFileRef[];
}

/**
 * Send a message of a DM. Where nothing needs a look, the socket event leaves
 * before this returns. Never rejects.
 */
export function sendDm(socket: Socket, payload: DmPayload): Promise<SendResult> {
  const nonce = payload.clientNonce || randomUuid();
  const known = unsent.get(nonce);
  if (getE2eeNeed() === 'none' && !known?.bound && !payload.files && socket.connected) {
    return emitDm(leaveWhileOff(nonce), socket, payload);
  }
  const chat = payload.directMessageGroupId ?? '';
  // What is on the screen as the message is written
  const drawn = viewOf().chats[chat]?.seen;
  const entry: Unsent = known ?? { chat, restarts: drawn?.restarts ?? {}, bound: false, tried: false };
  const retry = entry.tried;
  entry.tried = true;
  entry.bound ||= !!payload.files || !!drawn?.encrypted || encryptedNow(chat);
  unsent.set(nonce, entry);
  watch();
  return send(socket, { ...payload, clientNonce: nonce }, chat, nonce, entry, retry, writer()).then((result) => {
    if (result.success) unsent.delete(nonce);
    return result;
  }, (error: unknown) => {
    logger.error('[e2ee] a send failed', (error as Error)?.name);
    return couldNot();
  });
}

/** How often a connection that drops between the decision and the emit is waited for again. */
const CONNECTIONS = 3;
const DROPPED = Symbol('dropped');

/**
 * A connection is waited for first, and the way decided after it, so that a socket event leaves in
 * the tick of the decision: none lies in the socket's buffer while the answer could change.
 */
async function send(
  socket: Socket,
  payload: DmPayload,
  chat: string,
  nonce: string,
  entry: Unsent,
  retry: boolean,
  still: () => boolean,
): Promise<SendResult> {
  /** Everything that leaves asks this right before. */
  const out = (leave: () => Promise<SendResult>): Promise<SendResult> | typeof DROPPED => {
    if (!still()) return Promise.resolve(couldNot());
    return socket.connected ? leave() : DROPPED;
  };
  for (let round = 0; round < CONNECTIONS; round++) {
    const waiting = waitForConnection(socket, 5000);
    if (waiting !== null && !(await waiting)) break;
    const result = await decide(socket, payload, chat, nonce, entry, retry, still, out);
    if (result !== DROPPED) return result;
  }
  logger.error('[sendDm] Reconnection timed out');
  return failed(new SocketNotConnectedError());
}

async function decide(
  socket: Socket,
  payload: DmPayload,
  chat: string,
  nonce: string,
  entry: Unsent,
  retry: boolean,
  still: () => boolean,
  out: (leave: () => Promise<SendResult>) => Promise<SendResult> | typeof DROPPED,
): Promise<SendResult | typeof DROPPED> {
  const off = () => (entry.bound ? Promise.resolve(couldNot()) : out(() => emitDm(leaveWhileOff(nonce), socket, payload)));
  if (getE2eeNeed() === 'none') return off();
  const way = await settle();
  if (!way) return couldNot();
  if (way.kind === 'off') return off();
  const to = await reaches(chat, way);
  if (!to) return couldNot();
  if (to.group) return payload.files ? couldNot() : out(() => postGroup(socket, payload));

  if (way.kind === 'none') {
    const me = getAccessTokenUserId();
    if (!me || !still()) return couldNot();
    const answer = await leaveWithoutEngine(way.why, me, chat, nonce);
    if (!answer) return couldNot();
    if ('blocked' in answer) return blocked({ why: answer.blocked as 'too_old' });
    if (entry.bound) return couldNot();
    return out(() => emitDm(answer.leave, socket, payload));
  }

  if (!still()) return couldNot();
  // A leading tab of an older version would leave the files out
  const here = getE2eeSnapshot();
  if (payload.files?.length && here.phase === 'follower' && !here.leader?.sendsFiles) {
    return failed(new SendFailedError('E2EE_NOT_SENT', RELOAD_FOR_FILES));
  }
  const result = await ask({
    chat,
    with: to.other,
    id: nonce,
    spans: payload.spans,
    replyToId: payload.replyToId ?? null,
    pendingAttachments: payload.pendingAttachments ?? 0,
    files: payload.files,
    seen: { encrypted: entry.bound || encryptedNow(chat), restarts: entry.restarts },
    retry,
    edit: null,
  });
  if (!result.ok) {
    entry.bound ||= result.encrypted;
    return failed(result.error);
  }
  const { message } = result;
  if (!message) return couldNot();
  if (!message.sealed) return { success: true, messageId: message.id };
  const [row] = await openMessages(chat, [message as Message]);
  return { success: true, messageId: message.id, message: row };
}

type Asked =
  /** No message: an edit found stored from before, with what is stored. */
  | { readonly ok: true; readonly message: Message | null; readonly saved?: { sealed: string; revision: number } }
  | { readonly ok: false; readonly error: Error; readonly encrypted: boolean; readonly stored?: { sealed: string; revision: number } };

/** The engine's answer as the app's errors. */
async function ask(request: SendRequest): Promise<Asked> {
  const answer = await e2eeSend(request);
  const refused = (error: Error, encrypted = false): Asked => ({ ok: false, error, encrypted });
  switch (answer?.type) {
    case 'sent':
      return { ok: true, message: answer.message as Message };
    case 'saved':
      return { ok: true, message: null, saved: { sealed: answer.sealed, revision: answer.revision } };
    case 'blocked':
      return refused(new DmNotSentError(answer.blocked), answer.encrypted);
    case 'post_failed':
      return refused(
        answer.status === null
          ? new SendUnansweredError(COULD_NOT_SEND)
          : new SendFailedError(answer.code ?? 'E2EE_NOT_SENT', (!answer.encrypted && answer.message) || COULD_NOT_SEND),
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
  const still = writer();
  const way = await settle();
  if (!way || !still()) return no();
  if (way.kind === 'off') return sealed ? no() : readable(leaveWhileOff(message.id));
  const to = await reaches(chat, way);
  if (!to || !still()) return no();
  if (to.group) return sealed ? no() : readable(leaveForGroup(message.id));
  if (way.kind === 'none') {
    const me = getAccessTokenUserId();
    if (sealed || !me) return no();
    const answer = await leaveWithoutEngine(way.why, me, chat, message.id);
    return answer && 'leave' in answer && still() ? readable(answer.leave) : no();
  }
  if (sealed && message.sealedState?.state !== 'open') return no();
  // The row carries its files; the opened store holds them only while it still has the message
  const held = openedOf(message.id);
  const files = message.sealedFiles ?? (held ? (held.files ?? []) : undefined);
  // Without knowing them the edit would be sealed without its files
  // As a body, so that the editor shows these words
  if (sealed && !files) return no({ message: RELOAD_TO_SAVE });
  if (!sealed && encryptedNow(chat)) return no(new DmNotSentError({ why: 'no_edit' }));
  const known = viewOf().chats[chat];
  const result = await ask({
    chat,
    with: to.other,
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
      files,
    },
  });
  /** The row with what the server holds, opened. */
  const opened = async (held: { sealed: string; revision: number }) => {
    const [row] = await openMessages(chat, [
      { ...message, ...held, spans: [], sealedState: undefined, pendingSealed: undefined },
    ]);
    return row;
  };
  if (result.ok) {
    if (!result.message) return { type: 'saved', message: await opened(result.saved!) };
    if (!result.message.sealed) return { type: 'saved', message: result.message };
    const [row] = await openMessages(chat, [result.message]);
    return { type: 'saved', message: row };
  }
  if (result.stored) return { type: 'conflict', stored: await opened(result.stored), error: result.error };
  return no(result.error);
}

/** The reaction changes of a message go one after another, in the order pressed. */
interface Reacting {
  tail: Promise<unknown>;
  /** The readable reactions as the last answer of this run had them. */
  readable: readonly Reaction[] | null;
}

const reacting = new Map<string, Reacting>();

/** How often a change is applied again where another device of mine stored meanwhile. */
const REAPPLIES = 4;

/** Whether a reaction on this message of a DM goes through `reactDm`: else it is readable, as ever. */
export function reactsSealed(message: Message): boolean {
  const chat = message.directMessageGroupId;
  if (!chat || getE2eeNeed() === 'none') return false;
  return sealingNow(chat) !== null || !!message.sealedReactions?.length || reacting.has(message.id);
}

export interface DmReaction {
  /** As the screen shows it. */
  readonly message: Message;
  readonly emoji: string;
  readonly add: boolean;
  /** Write into every cache that holds the message; resolves once written, which waits for a page being loaded. */
  readonly apply: (change: (row: Message) => Message) => void | Promise<void>;
  /**
   * How the readable route already refused this press: the server says the chat is encrypted, or it could not be
   * learned that the chat is readable. Nothing more goes the readable way then.
   */
  readonly refused?: 'encrypted' | 'unknown';
  /** The readable routes, which answer with the message's reactions. `add` asks `guardDm` first. */
  readonly readable: {
    add(): Promise<readonly Reaction[]>;
    remove(): Promise<readonly Reaction[]>;
  };
}

/** The server's word that a readable reaction came too late: the chat is encrypted. */
const serverSaysEncrypted = (error: unknown) =>
  (error as { errorCode?: unknown } | null)?.errorCode === 'CHAT_ENCRYPTED';

/**
 * Add or take back my reaction on a message of a DM. The set shown changes at once and goes back if the change
 * fails. Resolves with the words to say where it was refused, else null. Never logs the reaction.
 */
export function reactDm(input: DmReaction): Promise<string | null> {
  const { message, emoji, add, apply } = input;
  const me = getAccessTokenUserId();
  if (!me) return Promise.resolve(null);
  const chat = message.directMessageGroupId!;
  const still = writer();
  // What is on the screen as the reaction is pressed
  const restarts = viewOf().chats[chat]?.seen.restarts ?? {};
  const pending = { id: randomUuid(), userId: me, emoji, add };
  // Later writes come after this one: taking the change off must not overtake putting it on
  const drawn = Promise.resolve(apply((row) => withPending(row, pending))).catch(() => {});
  const queue = reacting.get(message.id) ?? { tail: Promise.resolve(), readable: null };
  reacting.set(message.id, queue);
  const result = queue.tail
    .then(() => drawn)
    .then(() => (still() ? react(input, { me, chat, still, restarts, queue, pending: pending.id }) : null))
    .catch((error: unknown) => {
      logger.warn('[e2ee] a reaction could not be changed', (error as Error)?.name);
      return null;
    })
    .finally(() => {
      void apply((row) => withoutPending(row, pending.id));
      if (queue.tail === tail) reacting.delete(message.id);
    });
  const tail: Promise<unknown> = result;
  queue.tail = tail;
  return result;
}

interface Turn {
  readonly me: string;
  readonly chat: string;
  readonly still: () => boolean;
  readonly restarts: Seen['restarts'];
  readonly queue: Reacting;
  readonly pending: string;
}

async function react(input: DmReaction, turn: Turn): Promise<string | null> {
  const { message, emoji, add, readable } = input;
  const { me, chat, queue } = turn;
  const mine = (queue.readable ?? message.reactions).some((one) => one.emoji === emoji && one.userIds.includes(me));
  if (!add) {
    // One's own readable reaction can always be taken back, whatever the chat is now
    if (mine) {
      queue.readable = await readable.remove();
      const set = await mySet(message, chat, me);
      if (!set?.emoji.includes(emoji)) return null;
    }
    return changeSet(input, turn);
  }
  if (mine) return null;
  const sealing = sealingNow(chat);
  if (sealing === 'turning_on') return CANT_REACT;
  if (input.refused === 'unknown' && sealing !== 'sealed') return CANT_REACT;
  if (sealing === null && !input.refused) {
    try {
      queue.readable = await readable.add();
      return null;
    } catch (error) {
      if (!serverSaysEncrypted(error)) {
        if (!(error instanceof ChatEncryptedError)) throw error;
        // Not known to be encrypted, only not known to be readable
        if (sealingNow(chat) !== 'sealed') return CANT_REACT;
      }
    }
  }
  return changeSet(input, turn);
}

interface MySet {
  readonly revision: number;
  readonly state: OpenedReactions['state'];
  readonly emoji: readonly string[];
}

/** Open one stored set of mine; `waiting` where that takes too long. */
async function openMine(
  message: Message,
  chat: string,
  row: { userId: string; sealed: string; revision: number },
): Promise<MySet> {
  const [opened] = await openMessages(chat, [
    { ...message, sealed: undefined, sealedState: undefined, spans: [], sealedReactions: [row], openedReactions: undefined },
  ]);
  return opened.openedReactions?.find((one) => one.userId === row.userId) ?? { ...row, state: 'waiting', emoji: [] };
}

/** My newest stored set of the message, as far as this tab knows; null where there is none. */
async function mySet(message: Message, chat: string, me: string): Promise<MySet | null> {
  const onRow = message.sealedReactions?.find((one) => one.userId === me);
  const kept = setOf(message.id, me);
  if (kept && (!onRow || kept.revision >= onRow.revision)) {
    if (kept.state === 'open' || kept.state === 'damaged') return kept;
    return openMine(message, chat, { userId: me, sealed: kept.sealed, revision: kept.revision });
  }
  return onRow ? openMine(message, chat, onRow) : null;
}

/** The sealed way: apply the one change to my newest set, and again to whatever another device stored meanwhile. */
async function changeSet(input: DmReaction, turn: Turn): Promise<string | null> {
  const { message, emoji, add, apply } = input;
  const { me, chat, still } = turn;
  const way = await settle();
  if (!still()) return null;
  if (way?.kind !== 'engine') return CANT_REACT;
  const to = await reaches(chat, way);
  if (!to || to.group || !still()) return CANT_REACT;
  // A leading tab of an older version knows no reactions
  const here = getE2eeSnapshot();
  if (here.phase === 'follower' && !here.leader?.reacts) return RELOAD_FOR_REACTIONS;
  const view = viewOf().chats[chat];
  // Where a message would first ask the person, a reaction is refused
  if (view?.mode === 'asked' || sealingNow(chat) === 'turning_on') return CANT_REACT;

  let set = await mySet(message, chat, me);
  for (let attempt = 0; attempt <= REAPPLIES; attempt++) {
    if (!still()) return null;
    // Sending over a set that can't be read would erase what is in it; a damaged one holds nothing
    if (set && set.state !== 'open' && set.state !== 'damaged') return CANT_REACT;
    const next = applyChange(set?.state === 'open' ? set.emoji : [], emoji, add);
    if (next === 'full') return TOO_MANY_REACTIONS;
    if (next === 'same') {
      const held = set;
      if (held) void apply((row) => mergeSets(row, { openedReactions: [{ ...held, userId: me }] }));
      return null;
    }
    const answer = await e2eeReact({
      chat,
      with: to.other,
      id: randomUuid(),
      spans: [],
      replyToId: null,
      pendingAttachments: 0,
      seen: { encrypted: true, restarts: turn.restarts },
      retry: false,
      edit: null,
      reaction: { message: message.id, emoji: next, revision: set ? set.revision + 1 : 0 },
    });
    if (!still()) return null;
    if (answer?.type === 'reacted') {
      const { sealed, revision } = answer;
      const opened = { userId: me, revision, emoji: next, state: 'open' as const };
      keepSet(message.id, { ...opened, chat, sealed });
      // In one write with the end of the pending change, so that nothing flickers
      void apply((row) =>
        mergeSets(withoutPending(row, turn.pending), {
          sealedReactions: [{ userId: me, sealed, revision }],
          openedReactions: [opened],
        }),
      );
      return null;
    }
    if (answer?.type !== 'reaction_stale') {
      // No answer, or a server that failed: the set goes back, as in a readable chat
      const lost = !answer || (answer.type === 'post_failed' && (answer.status === null || answer.status >= 500));
      return lost ? null : CANT_REACT;
    }
    // The server holds less than the set this change was made on, as after it went back to a backup: its own is taken
    const gone = set && (!answer.sealed || answer.revision < set.revision) ? set.revision : null;
    if (gone !== null) dropSet(message.id, me, gone);
    const stored = answer.sealed ? { userId: me, sealed: answer.sealed, revision: answer.revision } : null;
    set = stored ? await openMine(message, chat, stored) : null;
    if (gone !== null) {
      const taken = stored && set
        ? { sealedReactions: [stored], openedReactions: [{ userId: me, revision: set.revision, state: set.state, emoji: set.emoji }] }
        : {};
      // Written before anything newer: a write of the set that follows must come after it
      await apply((row) => mergeSets(withoutSet(row, me, gone), taken));
    }
  }
  return CANT_REACT;
}

/**
 * Before anything else than text goes into a DM (a file, a reaction, a clip):
 * throws `ChatEncryptedError` unless the chat is readable, with `message` where
 * it is encrypted and "Couldn't send." where that could not be learned. Nothing
 * to wait for while encrypted chats are off here.
 */
export function guardDm(chat: string, message?: string): Promise<void> | void {
  if (getE2eeNeed() === 'none') return;
  return guard(chat, message, writer());
}

async function guard(chat: string, message: string | undefined, still: () => boolean): Promise<void> {
  const unknown = () => new ChatEncryptedError(COULD_NOT_SEND);
  const way = await settle();
  if (!way || !still()) throw unknown();
  if (way.kind === 'off') return;
  const to = await reaches(chat, way);
  if (!to) throw unknown();
  if (!to.group) {
    if (way.kind === 'none') {
      const me = getAccessTokenUserId();
      const answer = me ? await leaveWithoutEngine(way.why, me, chat, chat) : null;
      if (answer && 'blocked' in answer && answer.blocked === 'too_old') throw new ChatEncryptedError(message);
      if (!answer || !('leave' in answer)) throw unknown();
    } else {
      // What the device already holds against it needs no look
      assertReadableDm(viewOf().chats[chat], message);
      if (!(await checked(chat, to.other))) throw unknown();
      assertReadableDm(viewOf().chats[chat], message);
    }
  }
  if (!still()) throw unknown();
}

/** Whether the chat's records were read on this connection; given up on after a while. */
function checked(chat: string, other: string): Promise<boolean> {
  if (viewOf().chats[chat]?.checked) return Promise.resolve(true);
  e2eeOpenChat(chat, other);
  return new Promise((resolve) => {
    const done = (read: boolean) => {
      clearTimeout(timer);
      unsubscribe();
      resolve(read);
    };
    const unsubscribe = subscribeE2ee(() => {
      if (viewOf().chats[chat]?.checked) done(true);
    });
    const timer = setTimeout(() => done(false), SETTLE_MS);
  });
}
