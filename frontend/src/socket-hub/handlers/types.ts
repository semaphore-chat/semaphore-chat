import type { QueryClient } from '@tanstack/react-query';
import type { ServerEventPayloads } from '@semaphore-chat/shared';

/** What a handler may do outside the cache: today, hang up a call whose community is being deleted. */
export interface SocketHandlerContext {
  /** The community of the active call when it is a channel; null for a DM call or no call. */
  activeChannelCommunityId: string | null;
  /** Leaves the active call (the call bar's Leave). */
  leaveCall(): void;
}

/**
 * A handler function that updates TanStack Query cache in response to a
 * WebSocket event, and may react to the active call through `context`. No
 * React hooks — just payload, queryClient, and that context.
 */
export type SocketEventHandler<E extends keyof ServerEventPayloads> = (
  payload: ServerEventPayloads[E],
  queryClient: QueryClient,
  context?: SocketHandlerContext,
) => void | Promise<void>;
