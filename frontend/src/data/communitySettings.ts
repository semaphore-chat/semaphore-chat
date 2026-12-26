/**
 * A community's settings as the shell edits them (#848 C4, U3a): who may open which section, the community's
 * details, and saving, creating and deleting a community. The permission checks are these
 * (`useUserPermissions`: the instance OWNER passes every check; otherwise the actions of the user's roles in the
 * community, or on the instance for the instance-wide invite actions), read once for every section.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useMemo, useRef } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  communityControllerCreateMutation,
  communityControllerFindOneOptions,
  communityControllerFindOneQueryKey,
  communityControllerRemoveMutation,
  membershipControllerLeaveCommunityMutation,
  communityControllerUpdateMutation,
  communityControllerFindAllMineOptions,
} from '../api-client/@tanstack/react-query.gen';
import type { CommunityResponseDto, UpdateCommunityDto } from '../api-client/types.gen';
import { useMyInstanceRoles, useMyRolesForCommunity, useUserPermissions } from '../features/roles/useUserPermissions';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useFileUpload } from '../hooks/useFileUpload';
import { RBAC_ACTIONS } from '../constants/rbacActions';
import { invalidateCommunityQueries } from '../utils/queryInvalidation';
import { getHttpStatus } from '../utils/httpError';
import type { QueryStatus } from './channels';
import { channelAdminRights, type ChannelAdminRights } from './channelAdmin';
import { mentionGroupRights, type MentionGroupRights } from './communityMentionGroups';
import { moderationAdminRights, type ModerationRights } from './communityModeration';
import { memberAdminRights, roleAdminRights, type MemberAdminRights, type RoleAdminRights } from './communityPeople';
import { soundboardAdminRights, type SoundboardRights } from './communitySoundboard';
import { byOperation } from '../utils/operationKey';

/** Every section of a community's settings. */
export type CommunitySectionId =
  | 'overview'
  | 'channels'
  | 'private-channels'
  | 'roles'
  | 'custom-emoji'
  | 'soundboard'
  | 'mention-groups'
  | 'members'
  | 'invites'
  | 'moderation';

/** The actions the user holds: every action (the instance OWNER), or the union of their roles' actions. */
export type HeldActions = 'all' | ReadonlySet<string>;

export interface CommunitySettingsAccess {
  /** The user's roles are known: until then nothing is shown or hidden for good. */
  ready: boolean;
  /** Which sections the user may open. */
  sections: Readonly<Record<CommunitySectionId, boolean>>;
  /** Delete the community (`DELETE_COMMUNITY`, as the server's `DELETE /community/:id`). */
  deleteCommunity: boolean;
  /** Delete an invite that names only this community: its `DELETE_INVITE`. */
  deleteInvite: boolean;
  /** Delete any invite: the instance's `DELETE_INSTANCE_INVITE`. */
  deleteAnyInvite: boolean;
  /** Set, change or turn off the custom link: the community's `UPDATE_COMMUNITY` and `CREATE_INVITE`. */
  editCustomLink: boolean;
  /** What the user may do to the channels: the Channels and Private channels sections, and the channel list. */
  channels: ChannelAdminRights;
  /** What the user may do to the roles: the Roles section. */
  roles: RoleAdminRights;
  /** What the user may do to the members: the Members section. */
  members: MemberAdminRights;
  /** What the user may do in the Soundboard section. */
  soundboard: SoundboardRights;
  /** What the user may do to the mention groups: the Mention groups section. */
  mentionGroups: MentionGroupRights;
  /** What the user may do in the Moderation section. */
  moderation: ModerationRights;
}

const holds = (held: HeldActions, action: string) => held === 'all' || held.has(action);
const holdsAny = (held: HeldActions, actions: readonly string[]) => actions.some((action) => holds(held, action));

/**
 * Pure: who may open which section, by the gates the server uses. A section a user can only read
 * (every member reads the member list, the soundboard and the mention groups) is not theirs to manage: as in Discord,
 * it shows only to someone who can change something in it.
 */
export function communitySettingsAccess(community: HeldActions, instance: HeldActions): Omit<CommunitySettingsAccess, 'ready'> {
  const A = RBAC_ACTIONS;
  // The Channels and Private Channels sections open with CREATE_CHANNEL.
  const channels = holds(community, A.CREATE_CHANNEL);
  return {
    sections: {
      overview: holds(community, A.UPDATE_COMMUNITY),
      channels,
      'private-channels': channels,
      roles: holdsAny(community, [A.CREATE_ROLE, A.UPDATE_ROLE, A.DELETE_ROLE]),
      'custom-emoji': holds(community, A.MANAGE_EMOJIS),
      soundboard: holdsAny(community, [A.CREATE_SOUNDBOARD_SOUND, A.DELETE_SOUNDBOARD_SOUND]),
      'mention-groups': holdsAny(community, [
        A.CREATE_ALIAS_GROUP,
        A.UPDATE_ALIAS_GROUP,
        A.UPDATE_ALIAS_GROUP_MEMBER,
        A.DELETE_ALIAS_GROUP,
      ]),
      members: holdsAny(community, [A.UPDATE_MEMBER, A.DELETE_MEMBER, A.KICK_USER, A.BAN_USER, A.TIMEOUT_USER, A.CREATE_MEMBER]),
      // The server lists a community's invites to whoever may invite to it (#685): the community's CREATE_INVITE
      // (the instance OWNER passes 'all'), not the instance-wide CREATE_INSTANCE_INVITE.
      invites: holds(community, A.CREATE_INVITE),
      // The moderation section opens with the ban list or the power to time out (#688).
      moderation: holdsAny(community, [A.VIEW_BAN_LIST, A.TIMEOUT_USER]),
    },
    deleteCommunity: holds(community, A.DELETE_COMMUNITY),
    deleteInvite: holds(community, A.DELETE_INVITE),
    deleteAnyInvite: holds(instance, A.DELETE_INSTANCE_INVITE),
    editCustomLink: holds(community, A.UPDATE_COMMUNITY) && holds(community, A.CREATE_INVITE),
    channels: channelAdminRights(community),
    roles: roleAdminRights(community),
    members: memberAdminRights(community),
    soundboard: soundboardAdminRights(community),
    mentionGroups: mentionGroupRights(community),
    moderation: moderationAdminRights(community),
  };
}

/** Pure: the user may open at least one section, or delete the community (the community menu's "Community settings"). */
export function hasCommunitySettings(access: Pick<CommunitySettingsAccess, 'sections' | 'deleteCommunity'>): boolean {
  return access.deleteCommunity || Object.values(access.sections).some(Boolean);
}

const NONE: ReadonlySet<string> = new Set();

const heldBy = (roles: { roles: { actions: readonly string[] }[] } | undefined): ReadonlySet<string> =>
  roles ? new Set(roles.roles.flatMap((role) => role.actions)) : NONE;

export function useCommunitySettingsAccess(communityId: string): CommunitySettingsAccess {
  const { user, isLoading: userLoading } = useCurrentUser();
  const community = useMyRolesForCommunity(communityId);
  const instance = useMyInstanceRoles();
  const owner = user?.role === 'OWNER';
  const ready = owner || (!(userLoading && !user) && !community.isPending && !instance.isPending);
  const communityRoles = community.data;
  const instanceRoles = instance.data;
  return useMemo(() => {
    const access = owner
      ? communitySettingsAccess('all', 'all')
      : communitySettingsAccess(heldBy(communityRoles), heldBy(instanceRoles));
    return { ...access, ready };
  }, [owner, communityRoles, instanceRoles, ready]);
}

export interface CommunityDetails {
  id: string;
  name: string;
  description: string;
  /** The picture's file id (an authenticated file), or null. */
  avatarFileId: string | null;
  bannerFileId: string | null;
}

export const toCommunityDetails = (dto: CommunityResponseDto): CommunityDetails => ({
  id: dto.id,
  name: dto.name,
  description: dto.description ?? '',
  avatarFileId: dto.avatar ?? null,
  bannerFileId: dto.banner ?? null,
});

/** The community as its Overview edits it (the same query, and key, as the header's `useCommunity`). */
export function useCommunityDetails(communityId: string): {
  details: CommunityDetails | null;
  status: QueryStatus;
  refetch(): void;
  query: UseQueryResult<CommunityResponseDto>;
} {
  const query = useQuery(communityControllerFindOneOptions({ path: { id: communityId } }));
  const { data, status, refetch } = query;
  const details = useMemo(() => (data ? toCommunityDetails(data) : null), [data]);
  const retry = useCallback(() => void refetch(), [refetch]);
  return { details, status, refetch: retry, query: query as UseQueryResult<CommunityResponseDto> };
}

/** The limits the server's DTO sets (`CreateCommunityDto`), and a two-character minimum. */
export const COMMUNITY_NAME_MIN = 2;
export const COMMUNITY_NAME_MAX = 100;
export const COMMUNITY_DESCRIPTION_MAX = 500;

/** Pure: what is wrong with a community name, or null. */
export function communityNameError(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed.length === 0) return 'Enter a name for the community.';
  if (trimmed.length < COMMUNITY_NAME_MIN) return `Use at least ${COMMUNITY_NAME_MIN} characters.`;
  if (trimmed.length > COMMUNITY_NAME_MAX) return `Use at most ${COMMUNITY_NAME_MAX} characters.`;
  return null;
}

/** Pure: what is wrong with a description, or null. */
export function communityDescriptionError(description: string): string | null {
  return description.trim().length > COMMUNITY_DESCRIPTION_MAX ? `Use at most ${COMMUNITY_DESCRIPTION_MAX} characters.` : null;
}

/** A picture in a draft: as saved, taken away, or a new file to upload on Save. */
export type PictureDraft = { kind: 'keep' } | { kind: 'remove' } | { kind: 'replace'; file: File };

export const KEEP_PICTURE: PictureDraft = Object.freeze({ kind: 'keep' });

export interface CommunityDraft {
  name: string;
  description: string;
  avatar: PictureDraft;
  banner: PictureDraft;
}

/** Pure: the draft as it starts, from the saved details. */
export const draftFrom = (details: CommunityDetails): CommunityDraft => ({
  name: details.name,
  description: details.description,
  avatar: KEEP_PICTURE,
  banner: KEEP_PICTURE,
});

/** Pure: how many fields of the draft differ from the details it started from (the unsaved-changes bar's count). */
export function draftChanges(draft: CommunityDraft, saved: CommunityDetails): number {
  let changes = 0;
  if (draft.name !== saved.name) changes += 1;
  if (draft.description !== saved.description) changes += 1;
  if (draft.avatar.kind === 'replace' || (draft.avatar.kind === 'remove' && saved.avatarFileId !== null)) changes += 1;
  if (draft.banner.kind === 'replace' || (draft.banner.kind === 'remove' && saved.bannerFileId !== null)) changes += 1;
  return changes;
}

/** Which step of a save failed: the user is told which (a picture that would not upload, or the save itself). */
export class CommunitySaveError extends Error {
  constructor(
    readonly step: 'avatar' | 'banner' | 'save',
    readonly cause: unknown,
  ) {
    super(`Saving the community failed at ${step}`);
    this.name = 'CommunitySaveError';
  }
}

/**
 * Saves a draft: new pictures are uploaded first, then one PATCH with the fields that
 * changed. A removed picture is `null`, which the server's DTO takes (`@IsOptional`).
 */
export function useSaveCommunity(communityId: string): { save(draft: CommunityDraft, saved: CommunityDetails): Promise<void>; saving: boolean } {
  const queryClient = useQueryClient();
  const { uploadFile, isUploading } = useFileUpload();
  // A file uploaded by a save whose PATCH then failed: the retry sends the same file id instead of uploading it again.
  const uploadedIds = useRef(new WeakMap<File, string>());
  const update = useMutation({
    ...communityControllerUpdateMutation(),
    // The saved community at once (the form then starts from it, with no flash of the old values), then every list.
    onSuccess: (saved) => {
      queryClient.setQueryData(communityControllerFindOneQueryKey({ path: { id: communityId } }), saved);
      invalidateCommunityQueries(queryClient);
    },
  });
  const { mutateAsync } = update;

  const save = useCallback(
    async (draft: CommunityDraft, saved: CommunityDetails) => {
      const picture = async (step: 'avatar' | 'banner', value: PictureDraft): Promise<string | null | undefined> => {
        if (value.kind === 'keep') return undefined;
        if (value.kind === 'remove') return null;
        const alreadyUploaded = uploadedIds.current.get(value.file);
        if (alreadyUploaded !== undefined) return alreadyUploaded;
        try {
          const uploaded = await uploadFile(value.file, {
            resourceType: step === 'avatar' ? 'COMMUNITY_AVATAR' : 'COMMUNITY_BANNER',
            resourceId: communityId,
          });
          uploadedIds.current.set(value.file, uploaded.id);
          return uploaded.id;
        } catch (error) {
          throw new CommunitySaveError(step, error);
        }
      };
      const avatar = await picture('avatar', draft.avatar);
      const banner = await picture('banner', draft.banner);
      const body: UpdateCommunityDto = {};
      if (draft.name.trim() !== saved.name) body.name = draft.name.trim();
      if (draft.description.trim() !== saved.description) body.description = draft.description.trim() || null;
      if (avatar !== undefined) body.avatar = avatar;
      if (banner !== undefined) body.banner = banner;
      try {
        await mutateAsync({ path: { id: communityId }, body });
      } catch (error) {
        throw new CommunitySaveError('save', error);
      }
    },
    [communityId, mutateAsync, uploadFile],
  );
  return { save, saving: isUploading || update.isPending };
}

/** Whether the user may create a community (the instance's `CREATE_COMMUNITY`), and whether that is known yet. */
export function useCreateCommunityPermission(): { allowed: boolean; ready: boolean } {
  const { hasPermissions, isLoading } = useUserPermissions({ resourceType: 'INSTANCE', actions: [RBAC_ACTIONS.CREATE_COMMUNITY] });
  return { allowed: hasPermissions, ready: hasPermissions || !isLoading };
}

/** Creates a community (name and description) and returns its id. */
export function useCreateCommunity(): { create(input: { name: string; description: string }): Promise<string>; creating: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...communityControllerCreateMutation(),
    onSuccess: () => invalidateCommunityQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const create = useCallback(
    async ({ name, description }: { name: string; description: string }) => {
      const created = await mutateAsync({ body: { name: name.trim(), description: description.trim() || null } });
      return created.id;
    },
    [mutateAsync],
  );
  return { create, creating: mutation.isPending };
}

/**
 * Leaves the community (`DELETE /membership/leave/:communityId`). Nothing changes here until the server agrees; then
 * the community's lists are fetched again (the dock and the All sheet drop it). The server refuses the owner (403,
 * "Transfer ownership first, or delete the community."), and the caller shows its words.
 */
export function useLeaveCommunity(communityId: string): { leave(): Promise<void> } {
  const queryClient = useQueryClient();
  const { mutateAsync } = useMutation({
    ...membershipControllerLeaveCommunityMutation(),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAllMine') });
    },
  });
  const leave = useCallback(async () => {
    await mutateAsync({ path: { communityId } });
  }, [communityId, mutateAsync]);
  return { leave };
}

/**
 * Deletes the community for everyone (`DELETE /community/:id`). The other members hear it over the socket.
 * `remove` also resolves when the community has gone already: the server answers 404 to the instance owner, and 403
 * to anyone else, whose roles went with it. A 403 counts only after an earlier try of ours (it may have worked) and
 * once the community is not among mine.
 */
export function useDeleteCommunity(communityId: string): { remove(): Promise<void>; removing: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...communityControllerRemoveMutation(),
    // Only the lists: the deleted community's own query is not fetched again (a 404) while its screen goes away.
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAllMine') });
      void queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAll') });
    },
  });
  const { mutateAsync } = mutation;
  const sentFor = useRef<string | null>(null);
  const remove = useCallback(async () => {
    const retry = sentFor.current === communityId;
    sentFor.current = communityId;
    try {
      await mutateAsync({ path: { id: communityId } });
    } catch (error) {
      const status = getHttpStatus(error);
      if (status !== 404 && !(status === 403 && retry)) throw error;
      if (status === 403) {
        const mine = await queryClient
          .fetchQuery({ ...communityControllerFindAllMineOptions(), staleTime: 0 })
          .catch(() => null);
        if (mine === null || mine.some((community) => community.id === communityId)) throw error;
      }
      void queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAllMine') });
      void queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAll') });
    }
  }, [communityId, mutateAsync, queryClient]);
  return { remove, removing: mutation.isPending };
}
