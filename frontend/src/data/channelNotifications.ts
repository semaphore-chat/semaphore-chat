/**
 * A channel's notification level for the reader (the old `ChannelNotificationMenu`'s queries, lifted for the new
 * shell's chat header): the channel's own override ("all", "mentions" or "none"), or "default", which follows the
 * reader's default channel level. Setting "default" removes the override.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useMemo } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  notificationsControllerDeleteChannelOverrideMutation,
  notificationsControllerGetChannelOverrideOptions,
  notificationsControllerGetChannelOverridesQueryKey,
  notificationsControllerGetSettingsOptions,
  notificationsControllerSetChannelOverrideMutation,
} from '../api-client/@tanstack/react-query.gen';
import { notificationsControllerGetChannelOverrides } from '../api-client';
import type { ChannelNotificationOverrideDto } from '../api-client';
import { byOperation } from '../utils/operationKey';

export type ChannelLevel = 'all' | 'mentions' | 'none';
export type ChannelLevelChoice = ChannelLevel | 'default';

/** The level's words, as the old menu's. */
export const CHANNEL_LEVEL_TEXT: Record<ChannelLevel, string> = {
  all: 'All messages',
  mentions: 'Only @mentions',
  none: 'Nothing',
};

export interface ChannelNotifications {
  /** The channel's own choice; "default" while it has none (or it is loading). */
  choice: ChannelLevelChoice;
  /** The reader's default channel level (the old menu's fallback: mentions). */
  defaultLevel: ChannelLevel;
  /** What applies: the choice, or the default. */
  effective: ChannelLevel;
  loading: boolean;
  /** Both the channel's choice and the default have been read: `choice` is the server's, not a fallback. */
  known: boolean;
  busy: boolean;
  /** Sets the channel's level; rejects when the server refuses. */
  setChoice(choice: ChannelLevelChoice): Promise<void>;
}

const isLevel = (value: unknown): value is ChannelLevel => value === 'all' || value === 'mentions' || value === 'none';

/**
 * Every channel override of the reader's, in one request, or null on a server older than the endpoint. The generated
 * query as it stands would fail there, so this reads the status itself.
 */
async function fetchChannelOverrides(signal: AbortSignal): Promise<ChannelNotificationOverrideDto[] | null> {
  const { data, error, response } = await notificationsControllerGetChannelOverrides({ signal });
  if (response?.status === 404) return null;
  if (error !== undefined) throw error;
  return Array.isArray(data) ? data : null;
}

const NONE_MUTED: ReadonlySet<string> = new Set();

/**
 * Which of `channelIds` are muted (their level, or the default where they have none, is "Nothing"). Never one
 * request per channel: empty while loading, and on a server without the list of overrides.
 */
export function useMutedChannels(channelIds: readonly string[]): ReadonlySet<string> {
  // The server sends an event for a level changed elsewhere; an older one does not, so focus reads again.
  const { data: overrides } = useQuery({
    queryKey: notificationsControllerGetChannelOverridesQueryKey(),
    queryFn: ({ signal }) => fetchChannelOverrides(signal),
    refetchOnWindowFocus: true,
  });
  const { data: settings } = useQuery({ ...notificationsControllerGetSettingsOptions(), enabled: Array.isArray(overrides) });
  return useMemo(() => {
    if (!overrides || settings === undefined) return NONE_MUTED;
    const levels = new Map(overrides.map((override) => [override.channelId, override.level]));
    return new Set(channelIds.filter((id) => (levels.get(id) ?? settings.defaultChannelLevel) === 'none'));
  }, [channelIds, overrides, settings]);
}

export function useChannelNotifications(channelId: string, enabled = true): ChannelNotifications {
  const queryClient = useQueryClient();
  const { data: override, isLoading, isSuccess } = useQuery({ ...notificationsControllerGetChannelOverrideOptions({ path: { channelId } }), enabled });
  const { data: settings } = useQuery({ ...notificationsControllerGetSettingsOptions(), enabled });
  const invalidate = useCallback(
    () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: byOperation('notificationsControllerGetChannelOverride') }),
        queryClient.invalidateQueries({ queryKey: notificationsControllerGetChannelOverridesQueryKey() }),
      ]),
    [queryClient],
  );
  const set = useMutation({ ...notificationsControllerSetChannelOverrideMutation(), onSuccess: invalidate });
  const remove = useMutation({ ...notificationsControllerDeleteChannelOverrideMutation(), onSuccess: invalidate });
  const choice: ChannelLevelChoice = isLevel(override?.level) ? override.level : 'default';
  const defaultLevel: ChannelLevel = isLevel(settings?.defaultChannelLevel) ? settings.defaultChannelLevel : 'mentions';
  const { mutateAsync: setOverride } = set;
  const { mutateAsync: deleteOverride } = remove;
  const setChoice = useCallback(
    async (next: ChannelLevelChoice) => {
      if (next === 'default') await deleteOverride({ path: { channelId } });
      else await setOverride({ path: { channelId }, body: { level: next } });
    },
    [channelId, deleteOverride, setOverride],
  );
  return {
    choice,
    defaultLevel,
    effective: choice === 'default' ? defaultLevel : choice,
    loading: isLoading,
    known: isSuccess && settings !== undefined,
    busy: set.isPending || remove.isPending,
    setChoice,
  };
}
