/**
 * A community's custom invite link (`/invite/custom/:communityId`): one readable name per community that anyone with
 * an account on the server can join through. Reading it needs `CREATE_INVITE` there; setting and turning it off need
 * `UPDATE_COMMUNITY` too.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import { ErrorCode, customLinkProblem, type CustomLinkProblem } from '@semaphore-chat/shared';
import {
  inviteControllerGetCustomLinkOptions,
  inviteControllerGetCustomLinkQueryKey,
  inviteControllerRemoveCustomLinkMutation,
  inviteControllerSetCustomLinkMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { CustomLinkDto, PublicSettingsResponseDto } from '../api-client/types.gen';
import { invalidateInviteQueries } from '../utils/queryInvalidation';
import { errorCodeOf } from './oidc';

const PROBLEMS: Record<CustomLinkProblem, string> = {
  short: 'Use at least 3 characters.',
  long: 'Use 32 characters or fewer.',
  characters: 'Use only letters, numbers and hyphens.',
  hyphens: 'Start and end with a letter or number, and use one hyphen at a time.',
};

/** Pure: what is wrong with a lower-case name, in the words the form shows, or null. */
export function customLinkError(name: string): string | null {
  const problem = customLinkProblem(name);
  return problem === null ? null : PROBLEMS[problem];
}

export const CUSTOM_LINK_TAKEN_TEXT = 'That name is taken. Try another.';

/** Pure: the server refused the name because someone else has it, or it is reserved. */
export function isNameTaken(error: unknown): boolean {
  return errorCodeOf(error) === ErrorCode.CUSTOM_LINK_TAKEN;
}

/**
 * Pure: who the link lets in. `settings` is undefined until known. A sign-in provider may make accounts in every
 * registration mode, so with one the note doesn't say who has an account.
 */
export function customLinkNote(allowsSignUp: boolean, settings: PublicSettingsResponseDto | undefined): string {
  if (allowsSignUp) {
    return 'Anyone who knows or guesses this link can join this community, including people new to this server.';
  }
  if (settings?.oidc) {
    return 'Anyone who can sign in to this server and knows or guesses this link can join this community.';
  }
  const note = 'Anyone with an account on this server who knows or guesses this link can join this community.';
  if (!settings) return note;
  return settings.registrationMode === 'CLOSED'
    ? `${note} This server isn't taking new accounts.`
    : `${note} People without an account still need an invite link.`;
}

/** Pure: "1,204 joined with this link". */
export function customLinkJoined(uses: number): string {
  return `${uses.toLocaleString('en-US')} joined with this link`;
}

export function useCustomLink(communityId: string): UseQueryResult<CustomLinkDto> {
  // The count changes as people join, with no event: read it again each time the page opens.
  const query = useQuery({ ...inviteControllerGetCustomLinkOptions({ path: { communityId } }), staleTime: 0 });
  return query as UseQueryResult<CustomLinkDto>;
}

export function useSetCustomLink(communityId: string): { save(name: string): Promise<void>; saving: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...inviteControllerSetCustomLinkMutation(),
    onSuccess: (link) => {
      queryClient.setQueryData(inviteControllerGetCustomLinkQueryKey({ path: { communityId } }), link);
      invalidateInviteQueries(queryClient);
    },
  });
  const { mutateAsync } = mutation;
  const save = useCallback(
    async (name: string) => {
      await mutateAsync({ path: { communityId }, body: { name } });
    },
    [communityId, mutateAsync],
  );
  return { save, saving: mutation.isPending };
}

export function useRemoveCustomLink(communityId: string): { remove(): Promise<void> } {
  const queryClient = useQueryClient();
  const { mutateAsync } = useMutation({
    ...inviteControllerRemoveCustomLinkMutation(),
    onSuccess: () => {
      queryClient.setQueryData<CustomLinkDto>(
        inviteControllerGetCustomLinkQueryKey({ path: { communityId } }),
        (link) => link && { ...link, name: null, uses: 0 },
      );
      invalidateInviteQueries(queryClient);
    },
  });
  const remove = useCallback(async () => {
    await mutateAsync({ path: { communityId } });
  }, [communityId, mutateAsync]);
  return { remove };
}
