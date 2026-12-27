/**
 * Message, reaction and handover note JSON bodies: the shape and limits of
 * each, and the canonical JSON their writers produce.
 */
import {
  base64UrlToBytes,
  bytesToBase64Url,
  bytesToUuid,
  uuidToBytes,
} from './bytes';
import {
  codePointLength,
  encodeUtf8,
  JsonObject,
  JsonValue,
  MAX_WHOLE,
  own,
  parseJsonObject,
  utf8ByteLength,
} from './json';
import { messageTextLength } from '../messageLimits';
import { refused, ReadResult } from './refusal';
import type { ChatId, Hash, UserId } from './types';

export const MAX_MESSAGE_TEXT = 4000;
export const MAX_MESSAGE_SPANS = 1000;
export const MAX_MESSAGE_FILES = 10;
export const MAX_FILE_NAME = 255;
export const MAX_REACTIONS = 20;
export const MAX_REACTION = 64;
export const MAX_MESSAGE_JSON = 48892;
export const MAX_HANDOVER_JSON = 60000;

export type SealedKind = 'message' | 'reactions';

export interface MessageSpan {
  type: string;
  text?: string;
  userId?: string;
  specialKind?: string;
  communityId?: string;
  channelId?: string;
  aliasId?: string;
  emojiId?: string;
  bold?: boolean;
  italic?: boolean;
  strikethrough?: boolean;
  code?: boolean;
}

export interface MessageThumb {
  id: string;
  key: string;
  hash: string;
  size: number;
}

export interface MessageFileRef {
  id: string;
  key: string;
  hash: string;
  name: string;
  mime: string;
  size: number;
  width?: number;
  height?: number;
  thumb?: MessageThumb;
}

export interface MessageBody {
  spans: MessageSpan[];
  replyTo?: string;
  files?: MessageFileRef[];
}

export type MessageContent =
  | { readonly kind: 'message'; readonly body: MessageBody }
  | { readonly kind: 'reactions'; readonly emoji: string[] };

export interface NoteChat {
  readonly chat: ChatId;
  readonly number: number;
  readonly hash: Hash;
}

export interface NoteList {
  readonly generation: number;
  readonly number: number;
  readonly hash: Hash;
}

export interface NotePerson {
  readonly user: UserId;
  readonly lists: readonly NoteList[];
}

export interface Handover {
  readonly chats: readonly NoteChat[];
  readonly people: readonly NotePerson[];
  /** How many chats did not fit, also in the notes this one is made from. */
  readonly leftOut: number;
}

export interface HandoverRead {
  readonly handover: Handover;
  readonly jsonLength: number;
}

interface SpanFields {
  text?: string;
  userId?: string;
  specialKind?: string;
  communityId?: string;
  channelId?: string;
  aliasId?: string;
  emojiId?: string;
  bold?: boolean;
  italic?: boolean;
  strikethrough?: boolean;
  code?: boolean;
}

const SPAN_STRING_FIELDS = [
  'text',
  'userId',
  'specialKind',
  'communityId',
  'channelId',
  'aliasId',
  'emojiId',
] as const;

const SPAN_BOOL_FIELDS = ['bold', 'italic', 'strikethrough', 'code'] as const;

/** Whether text is a canonical lowercase UUID with dashes. */
export function isUuidText(value: JsonValue | undefined): value is string {
  if (typeof value !== 'string') return false;
  const bytes = uuidToBytes(value);
  return bytes !== null && bytesToUuid(bytes) === value;
}

/** Whether text is a strict base64url 32-byte value. */
export function isKey32Text(value: JsonValue | undefined): value is string {
  if (typeof value !== 'string') return false;
  const bytes = base64UrlToBytes(value);
  return (
    bytes !== null &&
    bytes.length === 32 &&
    bytesToBase64Url(bytes) === value
  );
}

function isU32(value: JsonValue | undefined): value is number {
  return (
    typeof value === 'number' &&
    Number.isInteger(value) &&
    value >= 0 &&
    value <= 0xffffffff
  );
}

function isU64Shape(value: JsonValue | undefined): value is number {
  return (
    typeof value === 'number' &&
    Number.isInteger(value) &&
    value >= 0 &&
    value <= 18446744073709551616
  );
}

function isByte(value: JsonValue | undefined): value is number {
  return (
    typeof value === 'number' &&
    Number.isInteger(value) &&
    value >= 0 &&
    value <= 0xff
  );
}

/** A file name without path parts and control characters. */
export function cleanFileName(name: string): string {
  let last = 0;
  for (let i = 0; i < name.length; i++) {
    const code = name.charCodeAt(i);
    if (code === 47 || code === 92) last = i + 1;
  }
  let clean = '';
  for (const char of name.slice(last)) {
    const code = char.codePointAt(0) ?? 0;
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) continue;
    clean += char;
  }
  return clean === '.' || clean === '..' ? '' : clean;
}

function parseSpan(value: JsonValue): MessageSpan | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return null;
  }
  const type = own(value, 'type');
  if (typeof type !== 'string') return null;
  const span: SpanFields = {};
  for (const field of SPAN_STRING_FIELDS) {
    const raw = own(value, field);
    if (raw === undefined || raw === null) continue;
    if (typeof raw !== 'string') return null;
    span[field] = raw;
  }
  for (const field of SPAN_BOOL_FIELDS) {
    const raw = own(value, field);
    if (raw === undefined || raw === null) continue;
    if (typeof raw !== 'boolean') return null;
    span[field] = raw;
  }
  return { type, ...span };
}

function parseThumb(value: JsonValue): MessageThumb | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return null;
  }
  const id = own(value, 'id');
  const key = own(value, 'key');
  const hash = own(value, 'hash');
  const size = own(value, 'size');
  if (!isUuidText(id) || !isKey32Text(key) || !isKey32Text(hash) || !isU64Shape(size)) {
    return null;
  }
  return { id, key, hash, size };
}

function parseFile(value: JsonValue): MessageFileRef | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return null;
  }
  const id = own(value, 'id');
  const key = own(value, 'key');
  const hash = own(value, 'hash');
  const name = own(value, 'name');
  const mime = own(value, 'mime');
  const size = own(value, 'size');
  if (
    !isUuidText(id) ||
    !isKey32Text(key) ||
    !isKey32Text(hash) ||
    typeof name !== 'string' ||
    typeof mime !== 'string' ||
    !isU64Shape(size)
  ) {
    return null;
  }
  const file: MessageFileRef = { id, key, hash, name, mime, size };
  for (const field of ['width', 'height'] as const) {
    const raw = own(value, field);
    if (raw === undefined || raw === null) continue;
    if (!isU32(raw)) return null;
    file[field] = raw;
  }
  const thumb = own(value, 'thumb');
  if (thumb !== undefined && thumb !== null) {
    const parsed = parseThumb(thumb);
    if (parsed === null) return null;
    file.thumb = parsed;
  }
  return file;
}

function parseMessageBody(value: JsonObject): MessageBody | null {
  const spansRaw = own(value, 'spans');
  if (!Array.isArray(spansRaw)) return null;
  const spans: MessageSpan[] = [];
  for (const raw of spansRaw) {
    const span = parseSpan(raw);
    if (span === null) return null;
    spans.push(span);
  }
  let replyTo: string | undefined;
  const replyRaw = own(value, 'replyTo');
  if (replyRaw !== undefined && replyRaw !== null) {
    if (!isUuidText(replyRaw)) return null;
    replyTo = replyRaw;
  }
  const filesRaw = own(value, 'files');
  let files: MessageFileRef[] | undefined;
  if (filesRaw !== undefined && filesRaw !== null) {
    if (!Array.isArray(filesRaw)) return null;
    files = [];
    for (const raw of filesRaw) {
      const file = parseFile(raw);
      if (file === null) return null;
      files.push(file);
    }
  }
  const body: MessageBody = { spans };
  if (replyTo !== undefined) body.replyTo = replyTo;
  if (files !== undefined && files.length > 0) body.files = files;
  return body;
}

function parseReactionsBody(value: JsonObject): string[] | null {
  const emojiRaw = own(value, 'emoji');
  if (!Array.isArray(emojiRaw)) return null;
  const emoji: string[] = [];
  for (const raw of emojiRaw) {
    if (typeof raw !== 'string') return null;
    emoji.push(raw);
  }
  return emoji;
}

/** The limits for a message or reactions, for sender and reader. */
export function withinMessageLimits(content: MessageContent): boolean {
  if (content.kind === 'reactions') {
    return (
      content.emoji.length <= MAX_REACTIONS &&
      content.emoji.every(
        (one, index) =>
          one.length > 0 &&
          codePointLength(one) <= MAX_REACTION &&
          !content.emoji.slice(0, index).includes(one),
      )
    );
  }
  const body = content.body;
  const files = body.files ?? [];
  return (
    body.spans.length <= MAX_MESSAGE_SPANS &&
    messageTextLength(body.spans) <= MAX_MESSAGE_TEXT &&
    files.length <= MAX_MESSAGE_FILES &&
    !(body.spans.length === 0 && files.length === 0) &&
    files.every(
      (file) =>
        codePointLength(file.name) <= MAX_FILE_NAME &&
        Number.isInteger(file.size) &&
        file.size >= 0 &&
        file.size <= MAX_WHOLE &&
        (file.thumb === undefined ||
          (Number.isInteger(file.thumb.size) &&
            file.thumb.size >= 0 &&
            file.thumb.size <= MAX_WHOLE)),
    )
  );
}

function shapeMessageBody(body: MessageBody): void {
  for (const file of body.files ?? []) {
    file.name = cleanFileName(file.name);
  }
}

/**
 * Steps 6 to 8 on the JSON bytes of a message or reactions: valid UTF-8 and
 * JSON (step 6), `v` is 1 (step 7), and the shape and limits (step 8).
 */
export function decodeMessageJson(
  kind: SealedKind,
  jsonBytes: Uint8Array,
): ReadResult<MessageContent> {
  const value = parseJsonObject(jsonBytes);
  if (value === null) return refused('damaged', 6, 'not JSON');
  if (own(value, 'v') !== 1) return refused('tooNew', 7, 'unknown body version');
  if (kind === 'message') {
    const body = parseMessageBody(value);
    if (body === null) return refused('damaged', 8, 'bad message shape');
    const content: MessageContent = { kind: 'message', body };
    if (!withinMessageLimits(content)) {
      return refused('damaged', 8, 'over a limit');
    }
    shapeMessageBody(body);
    return content;
  }
  const emoji = parseReactionsBody(value);
  if (emoji === null) return refused('damaged', 8, 'bad reactions shape');
  const content: MessageContent = { kind: 'reactions', emoji };
  if (!withinMessageLimits(content)) {
    return refused('damaged', 8, 'over a limit');
  }
  return content;
}

function spanToJson(span: MessageSpan): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  out.type = span.type;
  for (const field of SPAN_STRING_FIELDS) {
    const value = span[field];
    if (value !== undefined) out[field] = value;
  }
  for (const field of SPAN_BOOL_FIELDS) {
    const value = span[field];
    if (value !== undefined) out[field] = value;
  }
  return out;
}

function thumbToJson(thumb: MessageThumb): Record<string, unknown> {
  return {
    id: thumb.id,
    key: thumb.key,
    hash: thumb.hash,
    size: thumb.size,
  };
}

function fileToJson(file: MessageFileRef): Record<string, unknown> {
  const out: Record<string, unknown> = {
    id: file.id,
    key: file.key,
    hash: file.hash,
    name: file.name,
    mime: file.mime,
    size: file.size,
  };
  if (file.width !== undefined) out.width = file.width;
  if (file.height !== undefined) out.height = file.height;
  if (file.thumb !== undefined) out.thumb = thumbToJson(file.thumb);
  return out;
}

/** The canonical compact JSON of a message or reactions, or null over 48,892 bytes. */
export function encodeMessageContent(content: MessageContent): Uint8Array | null {
  let value: Record<string, unknown>;
  if (content.kind === 'message') {
    const body = content.body;
    value = { v: 1, spans: body.spans.map(spanToJson) };
    if (body.replyTo !== undefined) value.replyTo = body.replyTo;
    if (body.files !== undefined && body.files.length > 0) {
      value.files = body.files.map(fileToJson);
    }
  } else {
    value = { v: 1, emoji: content.emoji };
  }
  const bytes = encodeUtf8(JSON.stringify(value));
  return bytes.length > MAX_MESSAGE_JSON ? null : bytes;
}

function uuidBytes(value: JsonValue | undefined): Uint8Array | null {
  if (typeof value !== 'string') return null;
  const bytes = uuidToBytes(value);
  return bytes !== null && bytesToUuid(bytes) === value ? bytes : null;
}

function hashBytes(value: JsonValue | undefined): Hash | null {
  if (!isKey32Text(value)) return null;
  const bytes = base64UrlToBytes(value);
  if (bytes === null || bytes.length !== 32) return null;
  return bytes as Hash;
}

function parseHandoverShape(value: JsonObject): ReadResult<Handover> {
  const chatsRaw = own(value, 'chats');
  if (!Array.isArray(chatsRaw) || !chatsRaw.every((item) => typeof item === 'object' && item !== null && !Array.isArray(item))) {
    return refused('damaged', 10, 'bad chats');
  }
  const chats: NoteChat[] = [];
  for (const rawChat of chatsRaw) {
    const chatObject = rawChat as JsonObject;
    const chat = uuidBytes(own(chatObject, 'chat'));
    const number = own(chatObject, 'number');
    const hash = hashBytes(own(chatObject, 'hash'));
    const place = own(chatObject, 'place');
    if (
      chat === null ||
      !isU32(number) ||
      hash === null ||
      !isByte(place)
    ) {
      return refused('damaged', 10, 'bad chat');
    }
    if (place === 2 || place === 3) {
      return refused('tooNew', 10, `reserved place ${place}`);
    }
    if (place !== 1) return refused('damaged', 10, `unknown place ${place}`);
    chats.push({ chat: chat as ChatId, number, hash });
  }
  const peopleRaw = own(value, 'people');
  if (!Array.isArray(peopleRaw) || !peopleRaw.every((item) => typeof item === 'object' && item !== null && !Array.isArray(item))) {
    return refused('damaged', 10, 'bad people');
  }
  const people: NotePerson[] = [];
  for (const rawPerson of peopleRaw) {
    const personObject = rawPerson as JsonObject;
    const user = uuidBytes(own(personObject, 'user'));
    const listsRaw = own(personObject, 'lists');
    if (
      user === null ||
      !Array.isArray(listsRaw) ||
      !listsRaw.every((item) => typeof item === 'object' && item !== null && !Array.isArray(item))
    ) {
      return refused('damaged', 10, 'bad person');
    }
    const lists: NoteList[] = [];
    for (const rawList of listsRaw) {
      const listObject = rawList as JsonObject;
      const generation = own(listObject, 'generation');
      const number = own(listObject, 'number');
      const hash = hashBytes(own(listObject, 'hash'));
      if (
        !isU32(generation) ||
        !isU32(number) ||
        hash === null
      ) {
        return refused('damaged', 10, 'bad list');
      }
      lists.push({ generation, number, hash });
    }
    people.push({ user: user as UserId, lists });
  }
  const leftOut = own(value, 'left_out');
  if (!isU32(leftOut)) return refused('damaged', 10, 'bad left_out');
  return { chats, people, leftOut };
}

/** Steps 8 to 10 on the JSON bytes of a handover note. */
export function decodeHandoverJson(jsonBytes: Uint8Array): ReadResult<HandoverRead> {
  const value = parseJsonObject(jsonBytes);
  if (value === null) return refused('damaged', 8, 'not JSON');
  if (own(value, 'v') !== 1) return refused('tooNew', 9, 'unknown body version');
  const shape = parseHandoverShape(value);
  if ('outcome' in shape) return shape;
  return { handover: shape, jsonLength: jsonBytes.length };
}

function uuidText(bytes: Uint8Array): string {
  const text = bytesToUuid(bytes);
  if (text === null) throw new TypeError('not a 16-byte id');
  return text;
}

function hashText(bytes: Hash): string {
  if (bytes.length !== 32) throw new TypeError('not a 32-byte hash');
  return bytesToBase64Url(bytes);
}

interface WireChat {
  chat: string;
  place: number;
  number: number;
  hash: string;
}

function wireChat(chat: NoteChat): string {
  const wire: WireChat = {
    chat: uuidText(chat.chat),
    place: 1,
    number: chat.number,
    hash: hashText(chat.hash),
  };
  return JSON.stringify(wire);
}

function wirePerson(person: NotePerson): string {
  const wire = {
    user: uuidText(person.user),
    lists: person.lists.map((list) => ({
      generation: list.generation,
      number: list.number,
      hash: hashText(list.hash),
    })),
  };
  return JSON.stringify(wire);
}

/**
 * Chats first, then people in the order given, until 60,000 bytes are full.
 * What does not fit is left out, and `left_out` counts the chats among it.
 */
export function encodeHandoverJson(handover: Handover): Uint8Array {
  const open = '{"v":1,"chats":[';
  const middle = '],"people":[';
  const tail = (count: number) => `],"left_out":${count}}`;
  let room =
    MAX_HANDOVER_JSON -
    utf8ByteLength(open) -
    utf8ByteLength(middle) -
    utf8ByteLength(tail(0xffffffff));
  const chatItems: string[] = [];
  let allChats = true;
  for (const chat of handover.chats) {
    const item = wireChat(chat);
    const needed = utf8ByteLength(item) + (chatItems.length > 0 ? 1 : 0);
    if (needed > room) {
      allChats = false;
      break;
    }
    room -= needed;
    chatItems.push(item);
  }
  const personItems: string[] = [];
  if (allChats) {
    for (const person of handover.people) {
      const item = wirePerson(person);
      const needed = utf8ByteLength(item) + (personItems.length > 0 ? 1 : 0);
      if (needed > room) break;
      room -= needed;
      personItems.push(item);
    }
  }
  return encodeUtf8(
    open +
      chatItems.join(',') +
      middle +
      personItems.join(',') +
      tail(
        Math.min(
          handover.leftOut + handover.chats.length - chatItems.length,
          0xffffffff,
        ),
      ),
  );
}

