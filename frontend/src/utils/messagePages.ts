/** Reading one page of a channel's or DM's message list, or of a thread's replies: shared with the resync. */
import type { QueryKey } from '@tanstack/react-query';
import {
  messagesControllerFindAllForChannel,
  messagesControllerFindAllForGroup,
  threadsControllerGetReplies,
} from '../api-client/sdk.gen';
import type { ThreadRepliesResponseDto } from '../api-client/types.gen';
import type { MessagesPage } from './messageCacheUpdaters';
import type { OperationName } from './operationKey';
import { openMessages } from '../e2ee/chat/opener';

export interface MessageList {
  type: 'channel' | 'dm';
  id: string;
}

export async function fetchMessagesPage({
  type,
  id,
  pageParam,
  signal,
}: MessageList & { pageParam: string; signal: AbortSignal }): Promise<MessagesPage> {
  const query = { limit: 25, continuationToken: pageParam };
  if (type === 'channel') {
    const { data } = await messagesControllerFindAllForChannel({ path: { channelId: id }, query, throwOnError: true, signal });
    return data;
  }
  const { data } = await messagesControllerFindAllForGroup({ path: { groupId: id }, query, throwOnError: true, signal });
  // Encrypted messages are opened before the page reaches the cache
  return { ...data, messages: await openMessages(id, data.messages, signal) };
}

/** The list a query key reads, if it is a channel's or DM's message list. */
export function messageListFromKey(queryKey: QueryKey): MessageList | undefined {
  const { _id, path } = (queryKey[0] ?? {}) as { _id?: OperationName; path?: { channelId?: string; groupId?: string } };
  if (_id === 'messagesControllerFindAllForChannel' && path?.channelId) return { type: 'channel', id: path.channelId };
  if (_id === 'messagesControllerFindAllForGroup' && path?.groupId) return { type: 'dm', id: path.groupId };
  return undefined;
}

export interface ThreadList {
  parentMessageId: string;
  limit: number;
}

export async function fetchThreadPage({
  parentMessageId,
  limit,
  continuationToken,
  signal,
}: ThreadList & { continuationToken: string; signal: AbortSignal }): Promise<ThreadRepliesResponseDto> {
  const { data } = await threadsControllerGetReplies({
    path: { parentMessageId },
    query: { limit, continuationToken },
    throwOnError: true,
    signal,
  });
  return data;
}

/** The thread a query key reads from its start: the entry every writer uses, not a later page's. */
export function threadFromKey(queryKey: QueryKey): ThreadList | undefined {
  const { _id, path, query } = (queryKey[0] ?? {}) as {
    _id?: OperationName;
    path?: { parentMessageId?: string };
    query?: { limit?: number; continuationToken?: string };
  };
  if (_id !== 'threadsControllerGetReplies' || !path?.parentMessageId || !query?.limit) return undefined;
  if (query.continuationToken) return undefined;
  return { parentMessageId: path.parentMessageId, limit: query.limit };
}
