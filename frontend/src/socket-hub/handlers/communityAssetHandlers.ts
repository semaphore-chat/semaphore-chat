import type { QueryClient } from '@tanstack/react-query';
import type { ServerEvents } from '@semaphore-chat/shared';
import type { SocketEventHandler } from './types';
import { invalidateAliasGroupQueries } from '../../utils/queryInvalidation';
import { byOperation } from '../../utils/operationKey';

// =============================================================================
// Custom Emoji
// =============================================================================

export const handleCustomEmojiCreated: SocketEventHandler<
  typeof ServerEvents.CUSTOM_EMOJI_CREATED
> = (payload, queryClient: QueryClient) => {
  invalidateEmojiQueries(queryClient, payload.communityId);
};

export const handleCustomEmojiDeleted: SocketEventHandler<
  typeof ServerEvents.CUSTOM_EMOJI_DELETED
> = (payload, queryClient: QueryClient) => {
  invalidateEmojiQueries(queryClient, payload.communityId);
};

/** The emoji picker and the community's emoji admin list share this query. */
function invalidateEmojiQueries(queryClient: QueryClient, communityId: string) {
  queryClient.invalidateQueries({
    queryKey: byOperation('customEmojiControllerListCommunityEmojis', { path: { communityId } }),
  });
}

// =============================================================================
// Soundboard
// =============================================================================

export const handleSoundboardSoundCreated: SocketEventHandler<
  typeof ServerEvents.SOUNDBOARD_SOUND_CREATED
> = (payload, queryClient: QueryClient) => {
  invalidateSoundboardQueries(queryClient, payload.communityId);
};

export const handleSoundboardSoundDeleted: SocketEventHandler<
  typeof ServerEvents.SOUNDBOARD_SOUND_DELETED
> = (payload, queryClient: QueryClient) => {
  invalidateSoundboardQueries(queryClient, payload.communityId);
  // A deleted sound may be the one you picked for joining.
  invalidateEntranceQuery(queryClient, payload.communityId);
};

/** You picked (or cleared) your entrance sound on another device. */
export const handleEntranceSoundUpdated: SocketEventHandler<
  typeof ServerEvents.ENTRANCE_SOUND_UPDATED
> = (payload, queryClient: QueryClient) => {
  invalidateEntranceQuery(queryClient, payload.communityId);
};

function invalidateEntranceQuery(queryClient: QueryClient, communityId: string) {
  queryClient.invalidateQueries({
    queryKey: byOperation('soundboardControllerGetEntranceSound', { path: { communityId } }),
  });
}

/** The voice soundboard button and the sound admin list share this query. */
function invalidateSoundboardQueries(
  queryClient: QueryClient,
  communityId: string,
) {
  queryClient.invalidateQueries({
    queryKey: byOperation('soundboardControllerListCommunitySounds', { path: { communityId } }),
  });
}

// =============================================================================
// Alias (Mention) Groups
// =============================================================================

export const handleAliasGroupChanged: SocketEventHandler<
  | typeof ServerEvents.ALIAS_GROUP_CREATED
  | typeof ServerEvents.ALIAS_GROUP_UPDATED
  | typeof ServerEvents.ALIAS_GROUP_DELETED
  | typeof ServerEvents.ALIAS_GROUP_MEMBERS_UPDATED
> = (_payload, queryClient: QueryClient) => {
  invalidateAliasGroupQueries(queryClient);
};

// =============================================================================
// Webhooks
// =============================================================================

export const handleWebhookCreated: SocketEventHandler<
  typeof ServerEvents.WEBHOOK_CREATED
> = (payload, queryClient: QueryClient) => {
  invalidateWebhookQueries(queryClient, payload.channelId);
};

export const handleWebhookDeleted: SocketEventHandler<
  typeof ServerEvents.WEBHOOK_DELETED
> = (payload, queryClient: QueryClient) => {
  invalidateWebhookQueries(queryClient, payload.channelId);
};

function invalidateWebhookQueries(
  queryClient: QueryClient,
  channelId: string,
) {
  queryClient.invalidateQueries({
    queryKey: byOperation('webhooksControllerFindAllForChannel', { path: { channelId } }),
  });
}
