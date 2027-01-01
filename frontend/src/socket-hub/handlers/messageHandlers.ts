import type { QueryClient, InfiniteData } from '@tanstack/react-query';
import type {
  NewMessagePayload,
  UpdateMessagePayload,
  DeleteMessagePayload,
  ReactionAddedPayload,
  ReactionRemovedPayload,
  MessagePinnedPayload,
  MessageUnpinnedPayload,
  ThreadReplyCountUpdatedPayload,
  ReadReceiptUpdatedPayload,
  SealedReactionChangedPayload,
} from '@semaphore-chat/shared';
import type { MessagesInfiniteData } from '../../utils/messageCacheUpdaters';
import type {
  UnreadCountDto,
  UserControllerGetProfileResponse,
  DmPeerReadDto,
  PaginatedMessagesResponseDto,
} from '../../api-client';
import { messageQueryKeyForContext } from '../../utils/messageQueryKeys';
import { isNewMessageSeen } from '../../utils/activeContextTracking';
import {
  readReceiptsControllerGetUnreadCountsQueryKey,
  readReceiptsControllerGetDmPeerReadsQueryKey,
  userControllerGetProfileQueryKey,
  moderationControllerGetPinnedMessagesQueryKey,
  directMessagesControllerFindUserDmGroupsQueryKey,
} from '../../api-client/@tanstack/react-query.gen';
import {
  prependOrReconcileOptimistic,
  isDetachedFromLiveEdge,
} from '../../utils/messageCacheUpdaters';
import type { SocketEventHandler } from './types';
import { applyToMessage, replacedBy, writeFromEvent } from '../messageSync';
import type { ServerEvents } from '@semaphore-chat/shared';
import { byOperation } from '../../utils/operationKey';
import { inDmOrder } from '../../e2ee/chat/eventQueue';
import { needsOpener, openerGeneration, openMessages } from '../../e2ee/chat/opener';
import { forgetFiles } from '../../e2ee/chat/files';
import { dropOpened } from '../../e2ee/chat/openedStore';
import { unopened } from '../../e2ee/chat/rows';
import { mergeSets } from '../../e2ee/chat/reactions';
import { EMPTY_MESSAGE_FIELDS, type Message } from '../../types/message.type';

/**
 * A write into a DM's caches, after those of the events before it. With nothing waiting to be opened it happens
 * at once, as in a channel.
 */
async function ordered(dm: string | null | undefined, write: () => Promise<void>): Promise<void> {
  let written: Promise<void> | undefined;
  const run = () => {
    written = write();
  };
  if (!dm) run();
  else {
    const turn = inDmOrder(dm, run);
    if (turn) await turn;
  }
  await written;
}

/**
 * The same for an event that carries a message: an encrypted one is opened first. The opening starts as the event
 * arrives, so that the waits of several run side by side; only the write takes its turn.
 */
async function orderedMessage(message: Message, write: (message: Message) => Promise<void>): Promise<void> {
  const dm = message.directMessageGroupId;
  if (!dm || !needsOpener(message)) return ordered(dm, () => write(message));
  const asked = openerGeneration();
  const opening = openMessages(dm, [message]);
  let written: Promise<void> | undefined;
  await inDmOrder(dm, async () => {
    const [opened] = await opening;
    // Signed out meanwhile: nothing is written
    if (asked === openerGeneration()) written = write(opened);
  });
  await written;
}

// Registered for both NEW_MESSAGE and NEW_DM (they share the same payload shape).
export const handleNewMessage: SocketEventHandler<
  typeof ServerEvents.NEW_MESSAGE | typeof ServerEvents.NEW_DM
> = async (
  { message: received }: NewMessagePayload,
  queryClient: QueryClient,
) => {
  // An encrypted message goes to its DM and nowhere else
  const message = unopened(received);
  const queryKey = messageQueryKeyForContext(message);
  if (!queryKey) return;
  const contextId = message.channelId || message.directMessageGroupId;
  if (!contextId) return;

  // At the MESSAGE_MAX_PAGES cap the newest page gets evicted and pages[0]
  // is mid-history — inserting there would corrupt the timeline (see #404).
  const existing = queryClient.getQueryData<InfiniteData<PaginatedMessagesResponseDto>>(queryKey);
  const detached = isDetachedFromLiveEdge(existing);

  // Read before the cache write: the new row itself moves the list
  const seen = isNewMessageSeen(message);
  const session = openerGeneration();

  if (!detached) {
    // Reconciles in place with a matching optimistic (pending/failed) row
    // from the same author if the echo beats the sender's own ack — see
    // prependOrReconcileOptimistic (PR-13).
    await orderedMessage(message, (row) =>
      writeFromEvent<MessagesInfiniteData>(queryClient, queryKey, (old) => prependOrReconcileOptimistic(old, row)),
    );
  }

  // Signed out while it was opened: the lists and counts are another account's now
  if (session !== openerGeneration()) return;

  // Invalidate DM groups list so sidebar preview updates
  if (message.directMessageGroupId) {
    queryClient.invalidateQueries({
      queryKey: directMessagesControllerFindUserDmGroupsQueryKey(),
    });
  }

  // Increment unread count — skip for own messages
  const currentUser = queryClient.getQueryData<UserControllerGetProfileResponse>(
    userControllerGetProfileQueryKey(),
  );
  if (currentUser && message.authorId === currentUser.id) {
    // Own message while detached: sending implies "take me to the present" —
    // reset the window to the live edge (refetches the newest page).
    if (detached) {
      void queryClient.resetQueries({ queryKey, exact: true });
    }
    return;
  }

  // Skip the unread bump when the new row is seen as it arrives: the visible-range markAsRead would clear it
  // moments later, a badge flash. Scrolled up in the history, nothing marks it read, so the bump stays. Not
  // applied while detached from the live edge (#404): the message wasn't inserted.
  if (!detached && seen) {
    return;
  }

  const unreadQueryKey = readReceiptsControllerGetUnreadCountsQueryKey();
  let inserted = false;
  queryClient.setQueryData(unreadQueryKey, (old: UnreadCountDto[] | undefined) => {
    if (!old) return old;
    const index = old.findIndex(
      (c) => (c.channelId || c.directMessageGroupId) === contextId,
    );
    if (index >= 0) {
      const next = [...old];
      next[index] = { ...next[index], unreadCount: next[index].unreadCount + 1 };
      return next;
    }
    inserted = true;
    return [
      ...old,
      {
        channelId: message.channelId || undefined,
        directMessageGroupId: message.directMessageGroupId || undefined,
        unreadCount: 1,
        mentionCount: 0,
      },
    ];
  });

  // The message payload names the channel, not its community, so an entry
  // synthesized above has no communityId. Refetch the list once such an entry
  // exists so the server's row fills it in; an increment of an entry that is
  // already there keeps its communityId and refetches nothing.
  if (inserted) {
    void queryClient.invalidateQueries({ queryKey: unreadQueryKey });
  }
};

export const handleUpdateMessage: SocketEventHandler<typeof ServerEvents.UPDATE_MESSAGE> = async (
  { message }: UpdateMessagePayload,
  queryClient: QueryClient,
) => {
  await orderedMessage(unopened(message), (row) => applyToMessage(queryClient, row, replacedBy(row)));
};

export const handleDeleteMessage: SocketEventHandler<typeof ServerEvents.DELETE_MESSAGE> = async (
  { messageId, channelId, directMessageGroupId }: DeleteMessagePayload,
  queryClient: QueryClient,
) => {
  if (!channelId && !directMessageGroupId) return;
  // Remove thread replies cache if this was a thread parent.
  // Partial key (no query params) so all paginated variants are removed.
  queryClient.removeQueries({
    queryKey: byOperation('threadsControllerGetReplies', { path: { parentMessageId: messageId } }),
  });
  await ordered(directMessageGroupId, () => {
    dropOpened(messageId);
    forgetFiles(messageId);
    return applyToMessage(queryClient, { id: messageId, channelId, directMessageGroupId }, null);
  });
};

export const handleReactionAdded: SocketEventHandler<typeof ServerEvents.REACTION_ADDED> = async (
  { messageId, reaction, channelId, directMessageGroupId, parentMessageId }: ReactionAddedPayload,
  queryClient: QueryClient,
) => {
  await ordered(directMessageGroupId, () =>
    applyToMessage(queryClient, { id: messageId, channelId, directMessageGroupId, parentMessageId }, (message) => {
      const reactions = [...(message.reactions || [])];
      const index = reactions.findIndex((r) => r.emoji === reaction.emoji);
      if (index >= 0) reactions[index] = reaction;
      else reactions.push(reaction);
      return { ...message, reactions };
    }),
  );
};

export const handleReactionRemoved: SocketEventHandler<typeof ServerEvents.REACTION_REMOVED> = async (
  { messageId, reactions, channelId, directMessageGroupId, parentMessageId }: ReactionRemovedPayload,
  queryClient: QueryClient,
) => {
  await ordered(directMessageGroupId, () =>
    applyToMessage(queryClient, { id: messageId, channelId, directMessageGroupId, parentMessageId }, (message) => ({
      ...message,
      reactions,
    })),
  );
};

/** One person's sealed set changed, on a message that may not be loaded here: then nothing is written. */
export const handleSealedReactionChanged: SocketEventHandler<typeof ServerEvents.SEALED_REACTION_CHANGED> = async (
  { messageId, directMessageGroupId, userId, sealed, revision }: SealedReactionChangedPayload,
  queryClient: QueryClient,
) => {
  const ref = { id: messageId, directMessageGroupId };
  const carrier: Message = {
    ...EMPTY_MESSAGE_FIELDS,
    ...ref,
    authorId: null,
    spans: [],
    attachments: [],
    reactions: [],
    sentAt: '',
    sealedReactions: [{ userId, sealed, revision }],
  };
  await orderedMessage(carrier, (row) => applyToMessage(queryClient, ref, (old) => mergeSets(old, row)));
};

export const handleMessagePinned: SocketEventHandler<typeof ServerEvents.MESSAGE_PINNED> = async (
  { messageId, channelId, pinnedBy, pinnedAt }: MessagePinnedPayload,
  queryClient: QueryClient,
) => {
  await applyToMessage(queryClient, { id: messageId, channelId }, (message) => ({
    ...message,
    pinned: true,
    pinnedBy,
    pinnedAt,
  }));
  queryClient.invalidateQueries({
    queryKey: moderationControllerGetPinnedMessagesQueryKey({ path: { channelId } }),
  });
};

export const handleMessageUnpinned: SocketEventHandler<typeof ServerEvents.MESSAGE_UNPINNED> = async (
  { messageId, channelId }: MessageUnpinnedPayload,
  queryClient: QueryClient,
) => {
  await applyToMessage(queryClient, { id: messageId, channelId }, (message) => ({
    ...message,
    pinned: false,
    pinnedBy: null,
    pinnedAt: null,
  }));
  queryClient.invalidateQueries({
    queryKey: moderationControllerGetPinnedMessagesQueryKey({ path: { channelId } }),
  });
};

export const handleThreadReplyCountUpdated: SocketEventHandler<typeof ServerEvents.THREAD_REPLY_COUNT_UPDATED> = async (
  { parentMessageId, replyCount, lastReplyAt, channelId, directMessageGroupId }: ThreadReplyCountUpdatedPayload,
  queryClient: QueryClient,
) => {
  await ordered(directMessageGroupId, () =>
    applyToMessage(queryClient, { id: parentMessageId, channelId, directMessageGroupId }, (message) => ({
      ...message,
      replyCount,
      lastReplyAt,
    })),
  );
};

export const handleReadReceiptUpdated: SocketEventHandler<typeof ServerEvents.READ_RECEIPT_UPDATED> = (
  payload: ReadReceiptUpdatedPayload,
  queryClient: QueryClient,
) => {
  const { channelId, directMessageGroupId, lastReadMessageId } = payload;
  const id = channelId || directMessageGroupId;
  if (!id) return;

  const currentUser = queryClient.getQueryData<UserControllerGetProfileResponse>(
    userControllerGetProfileQueryKey(),
  );

  // The backend emits this event twice for a DM read: once to the reader's
  // user room WITHOUT `userId` (self-sync — always applies to us), and once
  // to the DM room WITH `userId` (seen-by fan-out to all participants,
  // including peers). Only zero OUR unread badge when the receipt isn't a
  // peer's. If `userId` is present but we don't have our own profile cached
  // yet, skip zeroing — the self-sync copy (no userId) will still clear it.
  const isPeerReceipt = !!payload.userId && payload.userId !== currentUser?.id;

  if (!isPeerReceipt) {
    const queryKey = readReceiptsControllerGetUnreadCountsQueryKey();
    queryClient.setQueryData(queryKey, (old: UnreadCountDto[] | undefined) => {
      if (!old) return old;
      const index = old.findIndex(
        (c) => (c.channelId || c.directMessageGroupId) === id,
      );
      if (index >= 0) {
        const next = [...old];
        next[index] = {
          ...next[index],
          unreadCount: 0,
          mentionCount: 0,
          lastReadMessageId,
          lastReadAt: new Date().toISOString(),
        };
        return next;
      }
      const updated: UnreadCountDto = {
        channelId: channelId || undefined,
        directMessageGroupId: directMessageGroupId || undefined,
        unreadCount: 0,
        mentionCount: 0,
        lastReadMessageId,
        lastReadAt: new Date().toISOString(),
      };
      return [...old, updated];
    });
  }

  // Direct cache update for DM peer reads (watermark-based "seen by" real-time sync)
  if (payload.userId && payload.directMessageGroupId) {
    // Skip if this is the current user's own read receipt
    if (currentUser && payload.userId === currentUser.id) return;

    const peerReadsKey = readReceiptsControllerGetDmPeerReadsQueryKey({
      path: { directMessageGroupId: payload.directMessageGroupId },
    });

    // Not loaded: one reader is not the list, and writing it would pass for the whole, fresh one. The first open
    // fetches. A first fetch already on its way may answer without this read, so it is started again.
    if (queryClient.getQueryData(peerReadsKey) === undefined) {
      void queryClient
        .cancelQueries({ queryKey: peerReadsKey })
        .then(() => queryClient.invalidateQueries({ queryKey: peerReadsKey }));
      return;
    }

    queryClient.setQueryData(peerReadsKey, (old: DmPeerReadDto[] | undefined) => {
      const entry: DmPeerReadDto = {
        userId: payload.userId!,
        lastReadAt: payload.lastReadAt,
      };
      if (!old) return old;
      const index = old.findIndex((p) => p.userId === payload.userId);
      if (index >= 0) {
        const next = [...old];
        next[index] = entry;
        return next;
      }
      return [...old, entry];
    });
  }
};
