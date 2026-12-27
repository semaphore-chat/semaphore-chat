/**
 * Your entrance sound in one community: the soundboard sound that plays for everyone when you join a voice channel
 * there. The choice is the server's to keep and play; this reads it, saves it and says what the dialog shows.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  soundboardControllerGetEntranceSoundOptions,
  soundboardControllerGetEntranceSoundQueryKey,
  soundboardControllerSetEntranceSoundMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { EntranceSoundDto, SoundboardSoundDto } from '../api-client/types.gen';
import { RBAC_ACTIONS } from '../constants/rbacActions';
import { useMyRolesForCommunity } from '../features/roles/useUserPermissions';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useCommunity } from './communities';
import { useCommunitySounds } from './communitySoundboard';

export const ENTRANCE_TITLE = 'Entrance sound';
export const ENTRANCE_NONE = 'None';
export const ENTRANCE_PLAY = 'Play';
export const ENTRANCE_STOP = 'Stop';
export const ENTRANCE_EMPTY = 'No sounds yet. An admin can add some in community settings.';
export const ENTRANCE_DELETED = 'The sound you picked was deleted. Pick another one.';
export const ENTRANCE_NO_RIGHT = "You can't use the soundboard in this community, so no sound plays when you join.";
export const ENTRANCE_LOAD_FAILED = "Couldn't load your entrance sound.";
export const ENTRANCE_SAVE_FAILED = "Couldn't save your entrance sound. Try again.";
/** A choice whose sound can't be named: you may no longer see the community's sounds. */
export const ENTRANCE_UNNAMED = 'Your sound';

export const entranceNote = (community: string): string =>
  `Plays for everyone when you join a voice channel in ${community}. Up to 6 seconds.`;

export type EntranceState = 'loading' | 'failed' | 'noRight' | 'noSounds' | 'deleted' | 'ready';

export interface EntranceInput {
  loading: boolean;
  failed: boolean;
  /** May use the soundboard here: `READ_SOUNDBOARD_SOUND` and `SPEAK`, as the server checks before playing. */
  allowed: boolean;
  soundCount: number;
  soundDeleted: boolean;
}

/** Pure: what the dialog shows, checked in this order. */
export function entranceState({ loading, failed, allowed, soundCount, soundDeleted }: EntranceInput): EntranceState {
  if (loading) return 'loading';
  if (failed) return 'failed';
  if (!allowed) return 'noRight';
  if (soundCount === 0) return 'noSounds';
  return soundDeleted ? 'deleted' : 'ready';
}

export interface EntranceSound {
  state: EntranceState;
  communityName: string;
  sounds: SoundboardSoundDto[];
  /** The picked sound, or null for none. */
  selected: string | null;
  saveFailed: boolean;
  /** Saves at once, and goes back to the old value if the server refuses. */
  choose(soundId: string | null): void;
  retry(): void;
  /** Forgets a failed save. */
  reset(): void;
}

export function useEntranceSound(communityId: string, enabled: boolean): EntranceSound {
  const queryClient = useQueryClient();
  const { community } = useCommunity(communityId);
  const { user } = useCurrentUser();
  const roles = useMyRolesForCommunity(communityId);
  const choice = useQuery({ ...soundboardControllerGetEntranceSoundOptions({ path: { communityId } }), enabled });
  const { sounds, query: list } = useCommunitySounds(communityId, { enabled });

  const owner = user?.role === 'OWNER';
  const held = new Set<string>(roles.data?.roles.flatMap((role) => role.actions) ?? []);
  const mayList = owner || held.has(RBAC_ACTIONS.READ_SOUNDBOARD_SOUND);
  const allowed = owner || (mayList && held.has(RBAC_ACTIONS.SPEAK));

  const queryKey = soundboardControllerGetEntranceSoundQueryKey({ path: { communityId } });
  const save = useMutation({
    ...soundboardControllerSetEntranceSoundMutation(),
    // One at a time: a second pick waits for the first, so the server ends at the last one.
    scope: { id: `entrance-sound-${communityId}` },
    onMutate: async ({ body }) => {
      await queryClient.cancelQueries({ queryKey });
      const before = queryClient.getQueryData<EntranceSoundDto>(queryKey);
      queryClient.setQueryData<EntranceSoundDto>(queryKey, { communityId, soundId: body.soundId, soundDeleted: false });
      return { before };
    },
    onError: (_error, _variables, context) => {
      queryClient.setQueryData(queryKey, context?.before);
      void queryClient.invalidateQueries({ queryKey });
    },
  });
  const { mutate, reset } = save;
  const choose = useCallback(
    (soundId: string | null) => mutate({ path: { communityId }, body: { soundId } }),
    [mutate, communityId],
  );
  const { refetch: refetchChoice } = choice;
  const { refetch: refetchList } = list;
  const { refetch: refetchRoles } = roles;
  const retry = useCallback(() => {
    void refetchChoice();
    void refetchList();
    void refetchRoles();
  }, [refetchChoice, refetchList, refetchRoles]);

  const state = entranceState({
    // Without the right to list them the sounds answer 403: that is "no right", not a failure.
    loading: choice.isPending || (!owner && roles.isPending) || (mayList && list.isPending),
    failed: choice.isError || (!owner && roles.isError) || (mayList && list.isError),
    allowed,
    soundCount: sounds.length,
    soundDeleted: choice.data?.soundDeleted ?? false,
  });

  return {
    state,
    communityName: community?.name ?? 'this community',
    sounds,
    selected: choice.data?.soundId ?? null,
    saveFailed: save.isError,
    choose,
    retry,
    reset,
  };
}
