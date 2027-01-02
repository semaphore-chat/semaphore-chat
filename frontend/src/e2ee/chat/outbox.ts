/**
 * One send, in the leading tab: the rules decide, this seals and posts. The sends of a chat go one after another
 * in the order they were written; chats don't wait for each other, and the state is taken one step at a time, so
 * the engine's other work goes on in between.
 *
 * A step runs in the engine's loop. Between the rules' last yes (`release`) and the request there is no await.
 *
 * Never logged: content, keys.
 */
import { e2ee } from '@semaphore-chat/shared';
import type { MessageDto } from '../../api-client/types.gen';
import type { Span } from '../../types/message.type';
import { logger } from '../../utils/logger';
import { createHeader, openSeal, sealKey, sealMessage, type DeviceKeys, type SendingKey } from '../crypto';
import type { DeviceApi } from '../device/api';
import type { ListBook, AcceptedPeople } from '../device/lists';
import {
  chat as chatOf,
  draft as draftOf,
  keyMade,
  mode as modeOf,
  outgoing,
  own,
  release,
  seen as seenOf,
  stillGood,
  type Answer,
  type Blocked,
  type Event,
  type Id,
  type Plan,
  type Seen,
  type State,
  type Unsaved,
} from '../rules';
import { keepKey, openKeyOf, type OpenKey } from './keyCache';
import { editDm, postDm, putReaction, type DmBody, type PostReply } from './post';

/** How long a send that got no answer waits for a new connection before it is tried once more. */
export const RECONNECT_WAIT_MS = 5_000;
/** How long the first send of a connection waits for the chat's records. */
export const RECORDS_WAIT_MS = 10_000;
/** The longest wait a "too many requests" answer may ask for. */
export const MAX_RETRY_AFTER_MS = 10_000;
/** How often the gate is asked again for one send, at most. */
const MAX_ROUNDS = 6;
/** How long dropping a reaction's draft waits for its turn. */
const DONE_MS = 5_000;

export interface SendRequest {
  /** The DM and its other member, as the app knows it. */
  readonly chat: string;
  readonly with: string;
  /** A new message's id, which is also its row's nonce; an edit's own for this attempt. */
  readonly id: string;
  readonly spans: readonly Span[];
  readonly replyToId: string | null;
  readonly pendingAttachments: number;
  /** A new message's files, already uploaded encrypted. They only go into a sealed message. */
  readonly files?: readonly e2ee.MessageFileRef[];
  /** What the screen was drawn with. */
  readonly seen: Seen;
  /** The same message was tried before. */
  readonly retry: boolean;
  readonly edit: {
    readonly message: string;
    readonly revision: number;
    readonly sealed: boolean;
    readonly files?: readonly e2ee.MessageFileRef[];
    /** The attachment ids a readable edit keeps. */
    readonly attachments?: readonly string[];
  } | null;
  /**
   * My whole set of reactions on a message, as it is to be stored. With this, `id` is only the draft's: it passes
   * the gate as a message does, and nothing else of the request is written.
   */
  readonly reaction?: { readonly message: string; readonly emoji: readonly string[]; readonly revision: number };
}

export type SendBlocked =
  | Exclude<Blocked, { readonly why: 'started_over' }>
  /** `count`: the person's restarts when it was blocked, which "Send" accepts. */
  | { readonly why: 'started_over'; readonly user: Id; readonly count: number }
  /** Files can't go into an encrypted chat; the text is too long for one; a readable message can't be edited there. */
  | { readonly why: 'files' | 'too_long' | 'no_edit' };

export type SendAnswer =
  | { readonly type: 'sent'; readonly message: MessageDto }
  /** `encrypted`: this message may no longer go readable. */
  | { readonly type: 'blocked'; readonly blocked: SendBlocked; readonly encrypted: boolean }
  /** `message`: the server's words, of a readable message only. */
  | {
      readonly type: 'post_failed';
      readonly status: number | null;
      readonly code: string | null;
      readonly message: string | null;
      readonly encrypted: boolean;
    }
  /** An edit that was stored before: its answer was lost then. */
  | { readonly type: 'saved'; readonly sealed: string; readonly revision: number }
  /** An edit of a sealed message that another of my devices edited: what is stored now. */
  | { readonly type: 'conflict'; readonly sealed: string; readonly revision: number }
  /** My set of reactions is stored. */
  | { readonly type: 'reacted'; readonly sealed: string; readonly revision: number }
  /** Another revision of my set is stored: what it is, or null for none. */
  | { readonly type: 'reaction_stale'; readonly sealed: string | null; readonly revision: number }
  | { readonly type: 'other_person' };

export interface OutboxHost {
  readonly userId: string;
  readonly api: DeviceApi;
  readonly book: ListBook;
  /** Run in the engine's loop. Null if it could not start before `until`. */
  step<T>(until: number, work: () => Promise<T>): Promise<T | null>;
  // Only within a step
  state(): State | null;
  keys(): DeviceKeys | null;
  people(): AcceptedPeople;
  change(event: Event): Promise<Answer | null>;
  commit<T>(make: (state: State) => Unsaved<T>): Promise<T | null>;
  /** Read both people's lists and the records, and post what the server lost. */
  refresh(chat: string, withUser: string): Promise<void>;
  registerAgain(): void;
  // Outside a step
  /** Resolves once the chat's records were read on this connection, or after `ms`. */
  whenChecked(chat: string, withUser: string, ms: number): Promise<void>;
  /** Give the rules the chat's held headers whose writer's head is known by now. */
  hearHeldHeaders(): Promise<void>;
  /** Whether a new connection began within `ms`. */
  reconnected(ms: number): Promise<boolean>;
}

const b64 = e2ee.bytesToBase64Url;
const uuid = (text: string) => e2ee.uuidToBytes(text);

/** A span as the sealed content has it: no nulls. */
function contentSpan(span: Span): e2ee.MessageSpan {
  return Object.fromEntries(
    Object.entries(span).filter(([, value]) => value !== null && value !== undefined),
  ) as unknown as e2ee.MessageSpan;
}

function contentOf(
  request: Pick<SendRequest, 'spans' | 'replyToId' | 'files' | 'edit' | 'reaction'>,
): e2ee.MessageContent {
  if (request.reaction) return { kind: 'reactions', emoji: [...request.reaction.emoji] };
  const files = request.edit ? request.edit.files : request.files;
  return {
    kind: 'message',
    body: {
      spans: request.spans.map(contentSpan),
      ...(request.replyToId ? { replyTo: request.replyToId } : {}),
      ...(files?.length ? { files: [...files] } : {}),
    },
  };
}

const fits = (content: e2ee.MessageContent) => {
  if (!e2ee.withinMessageLimits(content)) return false;
  const json = e2ee.encodeMessageContent(content);
  return json !== null && e2ee.padMessageContent(json) !== null;
};

/** The most a file's entry can take once it is uploaded: its ids, keys and measures are not known before. */
function largestRef(file: File, index: number): e2ee.MessageFileRef {
  const id = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
  const key = b64(new Uint8Array(32));
  const drawn = /^(image|video)\//i.test(file.type);
  return {
    id: id(2 * index),
    key,
    hash: key,
    name: e2ee.cleanFileName(file.name),
    mime: file.type || 'application/octet-stream',
    size: file.size,
    ...(drawn ? { width: 99_999, height: 99_999, thumb: { id: id(2 * index + 1), key, hash: key, size: 9_999_999 } } : {}),
  };
}

/** Whether a message with these spans and files can be sealed: the one rule of the counter and the send. */
export const fitsEncrypted = (spans: readonly Span[], replyToId: string | null, files: readonly File[] = []): boolean =>
  fits(
    contentOf({
      spans,
      replyToId,
      files: files.map(largestRef),
      edit: null,
    }),
  );

type Made = OpenKey & { readonly ref: string };
/** `stale`: ask the gate again; `again`: the same; else how it ended. */
type KeyOutcome = Made | 'stale' | 'again' | SendAnswer;

/** Bytes posted as an edit that no answer has settled. */
interface SentEdit {
  /** The key, the message's revision and the hash of its content: the same three, the same bytes. */
  readonly of: string;
  readonly content: string;
  readonly bytes: string;
}

/** A hash of what an edit says: the text itself is not held on to. */
async function fingerprint(content: e2ee.MessageContent): Promise<string> {
  const text = new TextEncoder().encode(JSON.stringify(content));
  return b64(new Uint8Array(await crypto.subtle.digest('SHA-256', text)));
}

export class Outbox {
  private readonly host: OutboxHost;
  private readonly tails = new Map<string, Promise<unknown>>();
  /** By the edited message's id. */
  private readonly edits = new Map<string, SentEdit[]>();

  constructor(host: OutboxHost) {
    this.host = host;
  }

  /** Null: it could not be done in time, and nothing says whether it may be tried. */
  send(request: SendRequest, until: number): Promise<SendAnswer | null> {
    const before = this.tails.get(request.chat) ?? Promise.resolve();
    // Its time counts from its turn: waiting behind others takes none of it
    const time = until - Date.now();
    const result = before.then(() => this.run(request, Date.now() + time)).finally(() =>
      // A reaction leaves no draft behind, however it ended
      request.reaction ? this.change(Date.now() + DONE_MS, { type: 'done', message: request.id }) : undefined,
    );
    const tail: Promise<unknown> = result
      .catch(() => {})
      .then(() => {
        if (this.tails.get(request.chat) === tail) this.tails.delete(request.chat);
      });
    this.tails.set(request.chat, tail);
    return result;
  }

  private change(until: number, event: Event): Promise<Answer | null> {
    return this.host.step(until, () => this.host.change(event));
  }

  private async run(request: SendRequest, until: number): Promise<SendAnswer | null> {
    const { host } = this;
    const { chat, id } = request;
    if (Date.now() >= until) return null;
    await host.whenChecked(chat, request.with, Math.min(RECORDS_WAIT_MS, until - Date.now()));

    // The draft is written anew each time: what is on the screen now counts
    const written = await host.step(until, async (): Promise<SendAnswer | 'ok'> => {
      const state = host.state()!;
      const held = chatOf(state, chat)?.with;
      if (held && held !== request.with) return { type: 'other_person' };
      // A retry keeps what "Use them" accepted for this message, which only the draft knows of
      const restarts = new Map(Object.entries(request.seen.restarts));
      const draft = draftOf(state, id);
      if (request.retry) {
        for (const [user, count] of Object.entries(draft?.seen ?? {})) restarts.set(user, Math.max(count, restarts.get(user) ?? 0));
      }
      if (draft !== null) await host.change({ type: 'done', message: id });
      const seen = { ...request.seen, restarts: Object.fromEntries(restarts) };
      const answer = await host.change({ type: 'write', message: id, chat, with: request.with, seen });
      if (answer?.type === 'other_person') return { type: 'other_person' };
      if (request.retry) await host.change({ type: 'tap_retry', message: id });
      return 'ok';
    });
    if (written === null) return null;
    if (written !== 'ok') return written;

    let waited = false;
    let limited = false;
    let looked = false;
    // Once sealed, or refused as encrypted, whatever a later round says of it
    let bound = false;
    /** Grows where the stored revision turns out to be an earlier save of this edit. */
    let revision = request.edit?.revision ?? 0;
    for (let round = 0; round < MAX_ROUNDS; round++) {
      const asked = await host.step(until, async () => {
        // What they name has to count before the gate answers
        await host.hearHeldHeaders();
        const gate = await host.commit((state) => outgoing(state, id, Math.floor(Date.now() / 1000)));
        if (gate === null) return null;
        const encrypted = draftOf(host.state()!, id)?.encrypted === true;
        const restarts = seenOf(host.state()!, chat, request.with).restarts;
        // A message is asked about this by the screen; a reaction answers no question for the person
        const asks = !!request.reaction && modeOf(host.state()!, chat).type === 'asked';
        return { gate, encrypted, restarts, asks };
      });
      if (asked === null) return null;
      const { gate } = asked;
      let { encrypted } = asked;
      if (asked.asks) return { type: 'blocked', blocked: { why: 'could_not_send' }, encrypted: true };
      if (gate.kind === 'blocked') {
        const why = gate.blocked;
        // The server said the chat is encrypted before this device read why
        if (request.reaction && why.why === 'no_record' && !looked) {
          looked = true;
          if (!(await this.refreshed(request, until))) return null;
          continue;
        }
        const blocked: SendBlocked =
          why.why === 'started_over' ? { ...why, count: new Map(Object.entries(asked.restarts)).get(why.user) ?? 0 } : why;
        return { type: 'blocked', blocked, encrypted: encrypted || bound };
      }
      const { plan } = gate;
      const sealed = plan.sealed();
      bound ||= sealed;
      encrypted ||= bound;

      const refuse = async (why: 'files' | 'too_long' | 'no_edit'): Promise<SendAnswer> => {
        await this.change(until, { type: 'done', message: id });
        return { type: 'blocked', blocked: { why }, encrypted };
      };
      let key: Made | null = null;
      let body: DmBody;
      if (sealed) {
        if (request.pendingAttachments > 0) return refuse('files');
        if (request.edit && !request.edit.sealed) return refuse('no_edit');
        const content = contentOf(request);
        if (!fits(content)) return refuse('too_long');
        const made = await this.keyFor(request, plan, until);
        if (made === 'again') continue;
        if (made === 'stale') {
          await this.change(until, { type: 'refused', message: id, why: 'stale' });
          if (!(await this.refreshed(request, until))) return null;
          continue;
        }
        if ('type' in made) return made;
        key = made;
        const bytes = request.edit
          ? await this.editBytes(request, key, content, revision)
          : await this.seal(request, key, content, request.reaction?.revision ?? 0);
        if (bytes === null) return refuse('too_long');
        const attachments = request.edit
          ? []
          : (request.files ?? []).flatMap((file) => (file.thumb ? [file.id, file.thumb.id] : [file.id]));
        body = { kind: 'sealed', bytes, ...(attachments.length > 0 ? { attachments } : {}) };
      } else {
        if (request.files?.length) return refuse('files');
        // A sealed set never goes readable
        if (request.reaction) return refuse('no_edit');
        body = { kind: 'readable', spans: request.spans, pendingAttachments: request.pendingAttachments };
      }

      // The last yes, and the request in the same tick
      const posted = await host.step(until, async (): Promise<{ reply: Promise<PostReply> } | 'again'> => {
        await host.hearHeldHeaders();
        const state = host.state();
        if (state === null) return 'again';
        const leave = release(state, plan, Math.floor(Date.now() / 1000));
        if (!leave.ok || leave.release.key() !== (key?.ref ?? null)) return 'again';
        if (request.reaction) {
          const target = { user: host.userId, message: request.reaction.message };
          return { reply: putReaction(leave.release, target, body) };
        }
        const reply = request.edit
          ? editDm(
              leave.release,
              { user: host.userId, message: request.edit.message },
              body,
              request.edit.attachments,
            )
          : postDm(leave.release, { user: host.userId, chat, replyToId: request.replyToId }, body);
        return { reply };
      });
      if (posted === null) return null;
      if (posted === 'again') continue;
      const reply = await posted.reply;

      if (reply.ok) {
        if (request.edit) this.edits.delete(request.edit.message);
        await this.change(until, { type: 'done', message: id });
        if (request.reaction && body.kind === 'sealed') {
          return { type: 'reacted', sealed: body.bytes, revision: request.reaction.revision };
        }
        return { type: 'sent', message: reply.message };
      }
      const words = (reply.body as { message?: unknown } | null)?.message;
      const failed: SendAnswer = {
        type: 'post_failed',
        status: reply.status,
        code: reply.code,
        message: !encrypted && typeof words === 'string' ? words : null,
        encrypted,
      };
      const { status, code } = reply;
      if (status === null || status === 401 || status >= 500) {
        // Once more on a new connection, under the same id; the rules are told nothing
        if (waited || !(await host.reconnected(RECONNECT_WAIT_MS))) return failed;
        waited = true;
        continue;
      }
      if (status === 429) {
        const after = reply.retryAfterMs;
        if (limited || after === null || after > MAX_RETRY_AFTER_MS || Date.now() + after >= until) return failed;
        limited = true;
        await new Promise((resolve) => setTimeout(resolve, after));
        continue;
      }
      if (code === 'E2EE_KEY_STALE' || code === 'CHAT_NOT_ENCRYPTED' || code === 'CHAT_ENCRYPTED') {
        const why = code === 'CHAT_ENCRYPTED' ? 'encrypted' : 'stale';
        bound ||= code === 'CHAT_ENCRYPTED';
        await this.change(until, { type: 'refused', message: id, why });
        if (!(await this.refreshed(request, until))) return null;
        continue;
      }
      if (code === 'E2EE_REVISION_STALE' && request.reaction) {
        const stored = reply.body as { sealed?: unknown; revision?: unknown } | null;
        return typeof stored?.revision === 'number'
          ? {
              type: 'reaction_stale',
              sealed: typeof stored.sealed === 'string' ? stored.sealed : null,
              revision: stored.revision,
            }
          : failed;
      }
      if (code === 'E2EE_REVISION_STALE') {
        const stored = reply.body as { sealed?: unknown; revision?: unknown } | null;
        const sent = this.edits.get(request.edit?.message ?? '') ?? [];
        const own = sent.find((one) => one.bytes === stored?.sealed);
        if (own && typeof stored?.revision === 'number') {
          if (own.content !== (await fingerprint(contentOf(request)))) {
            // Other words than were stored: saved on top of my own
            revision = stored.revision;
            continue;
          }
          this.edits.delete(request.edit!.message);
          await this.change(until, { type: 'done', message: id });
          return { type: 'saved', sealed: own.bytes, revision: stored.revision };
        }
        // Somebody else's: what I posted before is of no more use
        this.edits.delete(request.edit?.message ?? '');
        await this.change(until, { type: 'done', message: id });
        return typeof stored?.sealed === 'string' && typeof stored.revision === 'number'
          ? { type: 'conflict', sealed: stored.sealed, revision: stored.revision }
          : failed;
      }
      if (code === 'E2EE_SESSION_NOT_ON_DEVICE') {
        await host.step(until, async () => host.registerAgain());
        return { type: 'blocked', blocked: { why: 'waiting' }, encrypted };
      }
      if (code === 'DM_BLOCKED') await this.change(until, { type: 'done', message: id });
      return failed;
    }
    return { type: 'blocked', blocked: { why: 'could_not_send' }, encrypted: true };
  }

  private async refreshed(request: SendRequest, until: number): Promise<boolean> {
    const done = await this.host.step(until, async () => {
      await this.host.refresh(request.chat, request.with);
      return true;
    });
    return done === true;
  }

  private async lists(user: string): Promise<e2ee.DeviceList[]> {
    return this.host.book.accepted(user, this.host.people());
  }

  /** The key of a sealed plan: the one held, opened again from my seal, or a new one. */
  private async keyFor(request: SendRequest, plan: Plan, until: number): Promise<KeyOutcome> {
    const ref = plan.key();
    if (ref !== null) {
      const held = openKeyOf(ref);
      if (held && e2ee.equal(held.header.chat, uuid(request.chat) as e2ee.ChatId)) return { ...held, ref };
      const opened = await this.openOwn(request, ref);
      return opened ?? 'stale';
    }
    return this.newKey(request, plan, until);
  }

  /** My own seal of a key this tab no longer holds. Null if it can't be opened. */
  private async openOwn(request: SendRequest, ref: string): Promise<Made | null> {
    const { host } = this;
    const reply = await host.api.keys([ref]);
    if (!reply.ok) return null;
    const row = reply.value.find((one) => one.ref === ref);
    const keys = host.keys();
    const bytes = row && e2ee.base64UrlToBytes(row.header);
    if (!row || !keys || !bytes) return null;
    try {
      const outer = await e2ee.readHeaderOuter(bytes);
      if ('outcome' in outer || b64(outer.keyRef) !== ref) return null;
      const chat = uuid(request.chat) as e2ee.ChatId;
      if (!e2ee.equal(outer.chat, chat)) return null;
      const people = [uuid(host.userId), uuid(request.with)] as [e2ee.UserId, e2ee.UserId];
      const lists = [...(await this.lists(host.userId)), ...(await this.lists(request.with))];
      const header = await e2ee.readHeader(bytes, { keyRef: outer.keyRef, chat, people, me: people[0], lists });
      if ('outcome' in header || !e2ee.equal(header.writer, keys.sign.public)) return null;
      const mine = e2ee.bytesToUuid(keys.sign.deviceId);
      const seal = row.seals.find((one) => one.device === mine);
      const sealed = seal && e2ee.base64UrlToBytes(seal.sealed);
      if (!sealed) return null;
      const key = await openSeal(sealed, header, keys.sign.deviceId, keys.seal);
      if ('outcome' in key) return null;
      keepKey(ref, { header, key });
      return { header, key, ref };
    } catch (error) {
      logger.warn('[e2ee] a sending key could not be opened', (error as Error)?.name);
      return null;
    }
  }

  private async newKey(request: SendRequest, plan: Plan, until: number): Promise<KeyOutcome> {
    const { host } = this;
    const keys = host.keys();
    const record = plan.record();
    const heads = plan.heads();
    const hash = record && e2ee.base64UrlToBytes(record.hash);
    const failed: SendAnswer = { type: 'blocked', blocked: { why: 'could_not_send' }, encrypted: true };
    if (!keys || !record || !heads || !hash) return failed;
    const people = [host.userId, request.with];
    const named = new Map<string, e2ee.DeviceList>();
    for (const user of people) {
      const head = heads[user];
      const list = (await this.lists(user)).find(
        (one) =>
          one.generation === head?.generation &&
          one.head.number === head.number &&
          b64(one.head.hash) === head.hash,
      );
      if (!list) return { type: 'blocked', blocked: { why: 'no_list', user }, encrypted: true };
      named.set(user, list);
    }
    const made = await createHeader(keys.sign, {
      user: uuid(host.userId) as e2ee.UserId,
      chat: uuid(request.chat) as e2ee.ChatId,
      record: { number: record.number, hash: hash as e2ee.Hash },
      members: people.map((user) => {
        const list = named.get(user)!;
        return {
          user: uuid(user) as e2ee.UserId,
          head: { generation: list.generation, number: list.head.number, hash: list.head.hash },
        };
      }),
      extension: new Uint8Array(),
    });
    if (!made.ok) return failed;
    const outer = await e2ee.readHeaderOuter(made.value.header);
    if ('outcome' in outer) return failed;
    const seals: { user: string; device: string; sealed: string }[] = [];
    for (const [user, device] of plan.sealTo()) {
      const list = named.get(user);
      const sealed = list && (await sealKey(outer, made.value.key, list, uuid(device) as e2ee.DeviceId));
      if (!sealed || !sealed.ok) return failed;
      seals.push({ user, device, sealed: b64(sealed.value) });
    }
    // Still what the rules want, before anything is uploaded
    const good = await host.step(until, async () => ({
      yes: stillGood(host.state()!, plan, Math.floor(Date.now() / 1000)),
      device: own(host.state()!).device,
    }));
    if (good === null) return failed;
    if (!good.yes) return 'again';
    const reply = await host.api.postKey({
      dm: request.chat,
      device: good.device,
      header: b64(made.value.header),
      seals,
    });
    if (!reply.ok) {
      if (reply.code === 'E2EE_KEY_STALE') return 'stale';
      if (reply.code === 'E2EE_SESSION_NOT_ON_DEVICE') {
        await host.step(until, async () => host.registerAgain());
        return { type: 'blocked', blocked: { why: 'waiting' }, encrypted: true };
      }
      return { type: 'post_failed', status: reply.status, code: reply.code, message: null, encrypted: true };
    }
    const ref = b64(outer.keyRef);
    const header: e2ee.Header = { ...outer, writer: keys.sign.public };
    keepKey(ref, { header, key: made.value.key });
    const noted = await host.step(until, async () => {
      await host.commit((state) => keyMade(state, plan, ref));
      return true;
    });
    return noted ? { header, key: made.value.key, ref } : failed;
  }

  /** An edit tried again posts the bytes it posted before: the server takes those as stored. */
  private async editBytes(
    request: SendRequest,
    key: Made,
    content: e2ee.MessageContent,
    revision: number,
  ): Promise<string | null> {
    const hash = await fingerprint(content);
    const of = `${key.ref} ${revision} ${hash}`;
    const message = request.edit!.message;
    const sent = this.edits.get(message) ?? [];
    const before = sent.find((one) => one.of === of);
    if (before) return before.bytes;
    const bytes = await this.seal(request, key, content, revision + 1);
    if (bytes !== null) this.edits.set(message, [...sent, { of, content: hash, bytes }]);
    return bytes;
  }

  private async seal(
    request: SendRequest,
    key: OpenKey,
    content: e2ee.MessageContent,
    revision: number,
  ): Promise<string | null> {
    const keys = this.host.keys();
    const target = request.reaction?.message ?? request.edit?.message ?? request.id;
    const message = uuid(target) as e2ee.MessageId | null;
    if (!keys || !message) return null;
    const sealed = await sealMessage(
      keys.sign,
      key.header,
      key.key as SendingKey,
      message,
      revision,
      content,
    );
    return sealed.ok ? b64(sealed.value) : null;
  }
}
