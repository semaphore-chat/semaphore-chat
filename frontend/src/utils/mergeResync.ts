/**
 * Merging the answer of a resync (socket-hub/messageSync.ts) into a loaded list. Pure. Message lists have their rows
 * newest first; a thread's replies are oldest first.
 */
import { isOptimisticMessageId, type MessagesInfiniteData, type MessagesPage } from './messageCacheUpdaters';
import { MESSAGE_MAX_PAGES } from './messageQueryKeys';
import type { ThreadRepliesResponseDto } from '../api-client/types.gen';
import type { Message } from '../types/message.type';
import { mergeRow } from '../e2ee/chat/rows';

/**
 * The server rows loaded when the connection came back. Rows that arrive later are on the far side of the gap, so
 * sharing one of those with the answer does not prove that the two lists join up.
 */
export interface Anchors {
  ids: Set<string>;
  oldestId?: string;
  oldestSentAt: number;
}

const time = (message: { sentAt: string }) => Date.parse(message.sentAt);
const serverRows = (data: MessagesInfiniteData) =>
  data.pages.flatMap((page) => page.messages).filter((m) => !isOptimisticMessageId(m.id));

/** The ids of the server rows cached now. */
export const serverIdsOf = (data: MessagesInfiniteData) => new Set(serverRows(data).map((m) => m.id));

export function anchorsOf(data: MessagesInfiniteData): Anchors {
  const rows = serverRows(data);
  const oldest = rows[rows.length - 1];
  return { ids: new Set(rows.map((m) => m.id)), oldestId: oldest?.id, oldestSentAt: oldest ? time(oldest) : 0 };
}

/**
 * The answer, read from the live edge, is the body. Unsent rows and rows that arrived during the read stay on top;
 * rows below what was read stay underneath, if the two join up. Any other cached row was deleted during a gap.
 *
 * `known` holds the server rows cached when this read started. Unlike `anchors`, which only proves that the lists
 * join, it decides what is new: the read covers everything that was already cached then.
 */
export function mergeResync(
  cached: MessagesInfiniteData,
  anchors: Anchors,
  answer: MessagesPage[],
  known: Set<string>,
): MessagesInfiniteData {
  const rows = cached.pages.flatMap((page) => page.messages);
  const answerRows = answer.flatMap((page) => page.messages);
  const answerIds = new Set(answerRows.map((m) => m.id));
  const cachedById = new Map(rows.map((m) => [m.id, m]));

  // Cached rows keep their `clientId` (their React key); a sent row the answer already has replaces its optimistic one.
  const unsent = rows.filter((m) => isOptimisticMessageId(m.id));
  const replaced = new Set<string>();
  const keepClientId = (read: Message): Message => {
    const message = mergeRow(cachedById.get(read.id), read);
    const optimistic = message.clientNonce
      ? unsent.find((m) => m.clientNonce === message.clientNonce && m.authorId === message.authorId)
      : undefined;
    if (optimistic) replaced.add(optimistic.id);
    const clientId = cachedById.get(message.id)?.clientId ?? optimistic?.clientId;
    return clientId ? { ...message, clientId } : message;
  };
  let body = answer.map((page) => ({ ...page, messages: page.messages.map(keepClientId) }));

  const joined = answerRows.some((m) => anchors.ids.has(m.id));
  const oldestAnswer = answerRows.length ? time(answerRows[answerRows.length - 1]) : -Infinity;

  // Don't add rows below the oldest loaded one: the list would grow at both ends at once, and the message list takes
  // a changed oldest row for an older-page load and moves the reader.
  const loaded = serverRows(cached);
  if (joined && loaded.length) {
    const oldestLoaded = time(loaded[loaded.length - 1]);
    let trimmed = false;
    body = body.map((page) => {
      const messages = page.messages.filter((m) => cachedById.has(m.id) || time(m) >= oldestLoaded);
      trimmed ||= messages.length !== page.messages.length;
      return { ...page, messages };
    });
    const last = body.filter((page) => page.messages.length).pop();
    // The backend's continuation token is the id of the page's last row (messages.service.ts, `findAllByField`).
    if (trimmed && last) last.continuationToken = last.messages[last.messages.length - 1].id;
  }

  const top = rows.filter((m) => {
    // Pending or failed.
    if (isOptimisticMessageId(m.id)) return !replaced.has(m.id);
    if (answerIds.has(m.id) || known.has(m.id)) return false;
    // New since the read started. An acked row's time is this device's clock, so its `clientId` counts too; older
    // pages loaded meanwhile are neither.
    return !!m.clientId || time(m) > oldestAnswer;
  });

  // Older rows than the read reached. Without a shared anchor and more history below, there may be a hole between
  // them and the answer, or they are gone.
  const keepTail = joined && !!answer[answer.length - 1]?.continuationToken;
  const placed = new Set(top.map((m) => m.id));
  const tail = keepTail
    ? cached.pages.map((page) => ({
        ...page,
        messages: page.messages.filter(
          (m) => !isOptimisticMessageId(m.id) && !answerIds.has(m.id) && !placed.has(m.id) && time(m) <= oldestAnswer,
        ),
      }))
    : [];

  body[0] = { ...body[0], messages: [...top, ...body[0].messages] };
  const filled = [...body, ...tail].filter((page) => page.messages.length);
  const pages = (filled.length ? filled : [body[0]]).slice(0, MESSAGE_MAX_PAGES);

  return { pages, pageParams: ['', ...pages.slice(0, -1).map((page) => page.continuationToken)] };
}

/**
 * A thread read from its start. While the answer has more to load, cached replies newer than it stay: they came live,
 * or from a page further on. Any other cached reply that the answer lacks was deleted.
 */
export function mergeThreadResync(
  cached: ThreadRepliesResponseDto,
  answer: ThreadRepliesResponseDto[],
): ThreadRepliesResponseDto {
  const replies = answer.flatMap((page) => page.replies);
  const continuationToken = answer[answer.length - 1]?.continuationToken;
  if (continuationToken) {
    const ids = new Set(replies.map((reply) => reply.id));
    const newest = time(replies[replies.length - 1]);
    replies.push(...cached.replies.filter((reply) => !ids.has(reply.id) && time(reply) > newest));
  }
  return { replies, continuationToken };
}
