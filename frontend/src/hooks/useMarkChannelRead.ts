/**
 * "Mark as read" for a channel that is not open: the newest message is the read mark, handed to the message list's
 * own marker (`useMessageVisibility`), which clears the counts at once and sends it over the socket.
 */
import { useCallback } from 'react';
import { messagesControllerFindAllForChannel } from '../api-client';
import { useConnectionState } from '../data/connection';
import { useMessageVisibility } from './useMessageVisibility';

/** Rejects when the newest message cannot be read, or there is no connection to send the mark on. */
export function useMarkChannelRead(channelId: string): () => Promise<void> {
  const connected = useConnectionState() === 'connected';
  const { markAsRead } = useMessageVisibility({ channelId });
  return useCallback(async () => {
    const { data } = await messagesControllerFindAllForChannel({ path: { channelId }, query: { limit: 1 }, throwOnError: true });
    const newest = data.messages[0]?.id;
    if (newest === undefined) return;
    // The marker drops a mark it has no socket for without a word.
    if (!connected) throw new Error('Not connected');
    markAsRead(newest);
  }, [channelId, connected, markAsRead]);
}
