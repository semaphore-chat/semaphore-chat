/**
 * Managing a community's channels (#848 C4, U3a part 2): who may do what, creating, renaming,
 * deleting and moving a channel, a private channel's members, the permission presets (the shared
 * `buildPresetOverwrites` / `detectPreset`, the same functions the backend e2e uses) and a text
 * channel's webhooks.
 *
 * Rights are the server's. Every channel action here is checked by the server on the channel (`UPDATE_CHANNEL`,
 * `DELETE_CHANNEL`, `CREATE_MEMBER`, `DELETE_MEMBER`, `MANAGE_WEBHOOKS`), but none of them is channel-scoped: an
 * overwrite cannot change it, and the only channel-level gate (a private channel's member list) passes for every
 * channel the user can see, which are the only ones listed. So the community's actions decide;
 * the instance OWNER passes every check. Changing a channel's privacy also needs
 * `MANAGE_CHANNEL_PERMISSIONS` (channels.service.ts `update`), which the Permissions tab's own gate covers.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useMemo } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  buildPresetOverwrites,
  detectPreset,
  presetDenies,
  splitView,
  type BuiltPreset,
  type DetectedPreset,
  type PresetId,
  type PresetOverwrite,
  type PresetRole,
  type StoredPresetId,
} from '@semaphore-chat/shared';
import {
  channelMembershipControllerCreateMutation,
  channelMembershipControllerFindAllForChannelOptions,
  channelMembershipControllerRemoveMutation,
  channelPermissionsControllerGetOverwritesOptions,
  channelPermissionsControllerReplaceOverwritesMutation,
  channelsControllerCreateMutation,
  channelsControllerMoveDownMutation,
  channelsControllerMoveUpMutation,
  channelsControllerRemoveMutation,
  channelsControllerUpdateMutation,
  rolesControllerGetCommunityRolesOptions,
  rolesControllerGetMyRolesForCommunityOptions,
  webhooksControllerCreateMutation,
  webhooksControllerFindAllForChannelOptions,
  webhooksControllerFindAllForChannelQueryKey,
  webhooksControllerRemoveMutation,
} from '../api-client/@tanstack/react-query.gen';
import type {
  ChannelDto,
  ChannelMembershipResponseDto,
  ChannelOverwriteDto,
  ReplaceOverwriteInputDto,
  UpdateChannelDto,
  WebhookDto,
} from '../api-client/types.gen';
import { RBAC_ACTIONS, ACTION_LABELS, type RbacAction } from '../constants/rbacActions';
import { useAllCommunityMembers } from '../hooks/useAllCommunityMembers';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { expectedRevisionField } from '../utils/concurrentEdits';
import { invalidateChannelMembershipQueries, invalidateChannelQueries } from '../utils/queryInvalidation';
import { invalidateChannelPermissionQueries } from '../socket-hub/handlers/communityHandlers';
import { getHttpStatus } from '../utils/httpError';
import { getErrorMessage } from '../utils/format';
import type { HeldActions } from './communitySettings';

// ---------------------------------------------------------------------------------------------------------------
// Rights

export interface ChannelAdminRights {
  /** Create a channel (`CREATE_CHANNEL`): the Channels sections' gate, and the list's "+". */
  create: boolean;
  /** Rename, move, and open the editor (`UPDATE_CHANNEL`). */
  update: boolean;
  /** Delete a channel (`DELETE_CHANNEL`). */
  remove: boolean;
  /** Add someone to a private channel (`CREATE_MEMBER`). */
  addMember: boolean;
  /** Take someone off a private channel (`DELETE_MEMBER`). */
  removeMember: boolean;
  /** A text channel's webhooks (`MANAGE_WEBHOOKS`). */
  webhooks: boolean;
}

const holds = (held: HeldActions, action: string) => held === 'all' || held.has(action);

/** Pure: what the user may do to the channels they can see, from the actions they hold in the community. */
export function channelAdminRights(held: HeldActions): ChannelAdminRights {
  const A = RBAC_ACTIONS;
  return {
    create: holds(held, A.CREATE_CHANNEL),
    update: holds(held, A.UPDATE_CHANNEL),
    remove: holds(held, A.DELETE_CHANNEL),
    addMember: holds(held, A.CREATE_MEMBER),
    removeMember: holds(held, A.DELETE_MEMBER),
    webhooks: holds(held, A.MANAGE_WEBHOOKS),
  };
}

/**
 * Pure: whether a channel may be deleted. The default `general` channel stays: the
 * server adds every new member to it (channels.service.ts `addUserToGeneralChannel`).
 */
export function canDeleteChannel(channel: Pick<ChannelDto, 'name'>, rights: Pick<ChannelAdminRights, 'remove'>): boolean {
  return rights.remove && channel.name !== 'general';
}

// ---------------------------------------------------------------------------------------------------------------
// Names

/** The server's limit (`CreateChannelDto`, `UpdateChannelDto`). */
export const CHANNEL_NAME_MAX = 100;

/** Slowmode's choices, Discord's list (the server caps it at six hours), as the native clients have them. */
export const SLOWMODE_CHOICES = [
  { seconds: 0, label: 'Off' },
  { seconds: 5, label: '5 seconds' },
  { seconds: 10, label: '10 seconds' },
  { seconds: 15, label: '15 seconds' },
  { seconds: 30, label: '30 seconds' },
  { seconds: 60, label: '1 minute' },
  { seconds: 120, label: '2 minutes' },
  { seconds: 300, label: '5 minutes' },
  { seconds: 600, label: '10 minutes' },
  { seconds: 900, label: '15 minutes' },
  { seconds: 1800, label: '30 minutes' },
  { seconds: 3600, label: '1 hour' },
  { seconds: 7200, label: '2 hours' },
  { seconds: 21600, label: '6 hours' },
] as const;

/** Pure: "30 seconds", "2 minutes", "1 hour": a preset's own words, else the largest whole unit. */
export function slowmodeLabel(seconds: number): string {
  const preset = SLOWMODE_CHOICES.find((choice) => choice.seconds === seconds);
  if (preset) return preset.label;
  const unit = (n: number, one: string) => (n === 1 ? `1 ${one}` : `${n} ${one}s`);
  if (seconds % 3600 === 0) return unit(seconds / 3600, 'hour');
  if (seconds % 60 === 0) return unit(seconds / 60, 'minute');
  return unit(seconds, 'second');
}

/**
 * Pure: the choices for a channel's field: the presets, plus each of `values` (what is stored, what is picked) in
 * its place when it is none of them, so the field never shows blank and a value set by another client can be
 * picked again.
 */
export function slowmodeOptions(...values: number[]): { seconds: number; label: string }[] {
  const choices: { seconds: number; label: string }[] = SLOWMODE_CHOICES.map((choice) => ({ ...choice }));
  for (const seconds of values) {
    if (!choices.some((choice) => choice.seconds === seconds)) choices.push({ seconds, label: slowmodeLabel(seconds) });
  }
  return choices.sort((a, b) => a.seconds - b.seconds);
}

/** The bitrates offered for a voice channel, in kbps. The server takes any whole number from 8 to 384. */
const VOICE_BITRATE_CHOICES = [8, 16, 32, 48, 64, 96, 128, 192, 256, 384];

/** Pure: the offered bitrates, plus each of `values` another client stored, in order. */
export function voiceBitrateOptions(...values: (number | null)[]): number[] {
  const extra = values.filter((value): value is number => value !== null);
  return [...new Set([...VOICE_BITRATE_CHOICES, ...extra])].sort((a, b) => a - b);
}

/**
 * Pure: what one listener downloads in an hour of one person talking, in MB.
 * An upper bound: redundant audio doubles the data up to 192 kbps (above that
 * it no longer fits), browsers send at most about 256 kbps of voice, and packet
 * headers add about 20 kbps.
 */
export function voiceMegabytesPerHour(kbps: number): number {
  const audio = kbps <= 192 ? 2 * kbps : Math.min(kbps, 256);
  return Math.round((audio + 20) * 0.45);
}

/** Pure: the words under a voice channel's Bitrate field. */
export function voiceBitrateHelp(kbps: number | null): string {
  if (kbps === null) return 'Everyone sends their voice at the quality picked in their own Voice & video settings.';
  const cap = kbps > 256 ? ' Web browsers send at most about 256 kbps of voice.' : '';
  return (
    `Everyone in this channel sends their voice at this rate. Higher sounds better: each listener uses up to about ` +
    `${voiceMegabytesPerHour(kbps)} MB an hour for each person talking.${cap} ` +
    `Changes apply right away in web browsers. The desktop and Android apps don't use this yet.`
  );
}

/** Pure: what is wrong with a channel name (trimmed; kept as typed otherwise), or null. */
export function channelNameError(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed.length === 0) return 'Enter a name for the channel.';
  if (trimmed.length > CHANNEL_NAME_MAX) return `Use at most ${CHANNEL_NAME_MAX} characters.`;
  return null;
}

/** Pure: a 409 for a taken name. The server's other 409 says the channel "just changed" during the save. */
export function channelNameTaken(error: unknown): boolean {
  return getHttpStatus(error) === 409 && !getErrorMessage(error, '').includes('just changed');
}

/** Pure: words for a failed create or rename. */
export function channelSaveMessage(error: unknown, verb: 'create' | 'save'): string {
  if (channelNameTaken(error)) return 'A channel with that name already exists. Pick another name.';
  if (getHttpStatus(error) === 409) return getErrorMessage(error, '');
  if (getHttpStatus(error) === 403) {
    return verb === 'create' ? "You can't create channels here any more." : getErrorMessage(error, "You can't change this channel any more.");
  }
  return verb === 'create' ? "Couldn't create the channel. Try again." : "Couldn't save the channel. Try again.";
}

/** The chat route of a channel (a voice channel's is its stage). */
export const channelPath = (communityId: string, channelId: string) => `/community/${communityId}/channel/${channelId}`;

// ---------------------------------------------------------------------------------------------------------------
// Create, update, delete, move

export type NewChannelType = 'TEXT' | 'VOICE';

export interface NewChannel {
  name: string;
  type: NewChannelType;
  isPrivate: boolean;
}

export function useCreateChannel(communityId: string): { create(input: NewChannel): Promise<ChannelDto>; creating: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...channelsControllerCreateMutation(),
    onSuccess: () => invalidateChannelQueries(queryClient),
  });
  const { mutateAsync } = mutation;
  const create = useCallback(
    ({ name, type, isPrivate }: NewChannel) => mutateAsync({ body: { name: name.trim(), type, isPrivate, communityId } }),
    [communityId, mutateAsync],
  );
  return { create, creating: mutation.isPending };
}

export function useDeleteChannel(): { remove(channelId: string): Promise<void> } {
  const queryClient = useQueryClient();
  const { mutateAsync } = useMutation({
    ...channelsControllerRemoveMutation(),
    onSuccess: () => invalidateChannelQueries(queryClient),
  });
  const remove = useCallback(
    async (channelId: string) => {
      await mutateAsync({ path: { id: channelId } });
    },
    [mutateAsync],
  );
  return { remove };
}

/** Moves a channel one place up or down among its type (the server's own move endpoints). */
export function useMoveChannel(communityId: string): { move(channelId: string, direction: 'up' | 'down'): Promise<void>; moving: boolean } {
  const queryClient = useQueryClient();
  const onSuccess = () => invalidateChannelQueries(queryClient);
  const up = useMutation({ ...channelsControllerMoveUpMutation(), onSuccess });
  const down = useMutation({ ...channelsControllerMoveDownMutation(), onSuccess });
  const { mutateAsync: moveUp } = up;
  const { mutateAsync: moveDown } = down;
  const move = useCallback(
    async (channelId: string, direction: 'up' | 'down') => {
      const options = { path: { id: channelId }, body: { communityId } };
      await (direction === 'up' ? moveUp(options) : moveDown(options));
    },
    [communityId, moveUp, moveDown],
  );
  return { move, moving: up.isPending || down.isPending };
}

// ---------------------------------------------------------------------------------------------------------------
// Presets

/** The preset cards: the three the builder makes, "Mods only" (not yet), and "Custom" (a set no preset makes). */
export type PresetCard = PresetId | 'MODS_ONLY' | 'CUSTOM';

export interface PresetDraft {
  card: PresetCard;
  postRoleIds: string[];
  membersCanAttach: boolean;
}

/** The attach switch belongs to Normal: a read-only kind reads back as "no attaching", which must not carry over. */
export const presetDraftFrom = (stored: DetectedPreset): PresetDraft => ({
  card: stored.preset,
  postRoleIds: [...stored.postRoleIds],
  membersCanAttach: stored.preset !== 'NORMAL' || stored.membersCanAttach,
});

/** Pure: the draft with `card` picked. Normal picked from another card lets members attach. */
export function chooseCard(draft: PresetDraft, card: PresetCard, postRoleIds: string[]): PresetDraft {
  const membersCanAttach = card === 'NORMAL' && draft.card !== 'NORMAL' ? true : draft.membersCanAttach;
  return { card, postRoleIds, membersCanAttach };
}

const sameIds = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((id) => b.includes(id));

/** Pure: the draft is a preset the builder makes, and differs from what is stored. */
export function presetChanged(draft: PresetDraft, stored: DetectedPreset): boolean {
  if (draft.card === 'MODS_ONLY' || draft.card === 'CUSTOM') return false;
  if (draft.card !== stored.preset) return true;
  if (draft.card === 'NORMAL') return draft.membersCanAttach !== stored.membersCanAttach;
  return !sameIds(draft.postRoleIds, stored.postRoleIds);
}

/** The user's rank among the community's roles: null for the instance OWNER (above every role). */
export interface PresetActor {
  /** Lowest position among the user's roles (a lower position ranks higher); null: the instance OWNER. */
  bestPosition: number | null;
  held: HeldActions;
  /** The roles the user holds in the community. */
  roleIds?: string[];
}

/** Pure: roles the actor may pick to post (strictly below them; every role for the OWNER), as the server allows. */
export function selectableRole(role: Pick<PresetRole, 'position'>, actor: Pick<PresetActor, 'bestPosition'>): boolean {
  return actor.bestPosition === null || role.position > actor.bestPosition;
}

/** Pure: the actions a preset takes from @everyone that the actor does not hold (the server refuses to deny those). */
export function presetMissing(preset: PresetId, actor: Pick<PresetActor, 'held'>): RbacAction[] {
  // Normal itself denies nothing (only "Members can attach files" off does: see `canTurnOffAttach`).
  if (actor.held === 'all' || preset === 'NORMAL') return [];
  const held = actor.held;
  return presetDenies(preset, false).filter((action) => !held.has(action)) as RbacAction[];
}

/** Pure: Normal's "Members can attach files" may be turned off: the server refuses to deny an action the actor lacks. */
export function canTurnOffAttach(actor: Pick<PresetActor, 'held'>): boolean {
  return actor.held === 'all' || actor.held.has(RBAC_ACTIONS.ATTACH_FILES);
}

/** Pure: the default posters for a read-only or announcement card: the roles below the actor that manage permissions. */
export function defaultPosters(roles: readonly PresetRole[], actor: Pick<PresetActor, 'bestPosition'>): string[] {
  return roles.filter((role) => selectableRole(role, actor) && role.actions.includes(RBAC_ACTIONS.MANAGE_CHANNEL_PERMISSIONS)).map((role) => role.id);
}

/** Pure: the overwrite set a draft writes, or null for a card that writes nothing (Mods only, Custom). */
export function buildDraft(draft: PresetDraft, roles: readonly PresetRole[], actor: Pick<PresetActor, 'bestPosition'>): BuiltPreset | null {
  if (draft.card === 'MODS_ONLY' || draft.card === 'CUSTOM') return null;
  return buildPresetOverwrites({
    preset: draft.card,
    postRoleIds: draft.postRoleIds,
    membersCanAttach: draft.membersCanAttach,
    roles,
    actorBestPosition: actor.bestPosition,
  });
}

/** A detected preset, with the preset value the server has stored for those rows. */
export type StoredDetected = DetectedPreset & { saved?: StoredPresetId };

/**
 * The lowest rank that could have written a preset: that of the lowest role that manages permissions, or the user's
 * own if lower. The builder allows the roles at or above its author by itself. Null: only the owner could.
 */
function authorPosition(roles: readonly PresetRole[], actor: Pick<PresetActor, 'bestPosition'>): number | null {
  const positions = roles.filter((role) => role.actions.includes(RBAC_ACTIONS.MANAGE_CHANNEL_PERMISSIONS)).map((role) => role.position);
  if (actor.bestPosition !== null) positions.push(actor.bestPosition);
  return positions.length > 0 ? Math.max(...positions) : null;
}

/**
 * `detectPreset` for this editor: Custom as well when the simple page would drop an allow by rebuilding the preset (a
 * role allowed only part of what the preset takes, which is not one the builder adds by itself for any author), so its
 * rows are kept.
 */
export function detectEditorPreset(
  rows: readonly PresetOverwrite[],
  roles: readonly PresetRole[],
  actor: Pick<PresetActor, 'bestPosition'>,
): DetectedPreset {
  const found = detectPreset(rows);
  if (found.preset === 'CUSTOM') return found;
  const built = buildPresetOverwrites({ ...found, preset: found.preset, roles, actorBestPosition: authorPosition(roles, actor) }).overwrites;
  const drops = splitView(rows).rows.some(
    (row) => row.targetType === 'ROLE' && row.allow.some((action) => !built.find((b) => b.roleId === row.roleId)?.allow.includes(action)),
  );
  return drops ? { preset: 'CUSTOM', postRoleIds: [], membersCanAttach: true } : found;
}

export const actionLabel = (action: string) =>
  action === 'READ_CHANNEL' ? 'View channel' : (ACTION_LABELS[action as RbacAction] ?? action);

/** Pure: "@everyone: can't send messages, attach files" for each stored overwrite (the Custom card's summary). */
export function summarizeOverwrites(
  overwrites: readonly { targetType: string; roleId: string | null; allow: readonly string[]; deny: readonly string[] }[],
  roles: readonly Pick<PresetRole, 'id' | 'name'>[],
): string[] {
  return overwrites.map((overwrite) => {
    const who =
      overwrite.targetType === 'EVERYONE'
        ? '@everyone'
        : overwrite.targetType === 'ROLE'
          ? (roles.find((role) => role.id === overwrite.roleId)?.name ?? 'Deleted role')
          : 'A member';
    const parts = [
      overwrite.allow.length ? `can ${overwrite.allow.map(actionLabel).join(', ').toLowerCase()}` : '',
      overwrite.deny.length ? `can't ${overwrite.deny.map(actionLabel).join(', ').toLowerCase()}` : '',
    ].filter(Boolean);
    return `${who}: ${parts.join('; ')}`;
  });
}

const PRESET_NAMES: Record<PresetId, string> = { NORMAL: 'Normal', READ_ONLY: 'Read-only', ANNOUNCEMENT: 'Announcement' };

/** Pure: the stored set in words, for a refused save: the preset's name where it is one, then each overwrite. */
export function storedSetLines(overwrites: readonly ChannelOverwriteDto[], roles: readonly Pick<PresetRole, 'id' | 'name'>[]): string[] {
  if (overwrites.length === 0) return ['Normal: everyone can talk'];
  const { preset } = detectPreset([...overwrites]);
  const lines = summarizeOverwrites(overwrites, roles);
  return preset === 'CUSTOM' ? lines : [PRESET_NAMES[preset], ...lines];
}

export interface ChannelPresetData {
  status: 'pending' | 'error' | 'success';
  roles: PresetRole[];
  actor: PresetActor;
  stored: StoredDetected;
  overwrites: ChannelOverwriteDto[];
  /** The stored privacy; undefined before it loads. */
  isPrivate?: boolean;
  /** The stored set's `revision`; undefined before it loads. */
  revision?: string;
  /** What this server accepts in an overwrite; undefined before it loads. */
  overridableActions?: readonly string[];
  /** For a public channel: how many on its list would stay if it were made private; undefined before it loads and for a private channel. */
  keptOnListCount?: number;
  refetch(): void;
  /** Loads the stored set and the roles again; null when that fails. */
  reload(): Promise<(PresetBase & { roles: PresetRole[] }) | null>;
}

/** The stored preset an editor's draft started from, with its revision. */
export interface PresetBase {
  stored: StoredDetected;
  revision?: string;
  /** The stored privacy. */
  isPrivate?: boolean;
  /** The stored rows themselves. */
  rows?: PresetOverwrite[];
}

/** Stored rows as the shared rules read them (the API lists only EVERYONE and ROLE rows). */
export const asRows = (overwrites: readonly ChannelOverwriteDto[]) => overwrites as unknown as PresetOverwrite[];

const NO_ROLES: PresetRole[] = [];
const NO_OVERWRITES: ChannelOverwriteDto[] = [];
const presetRoles = (roles: readonly PresetRole[]): PresetRole[] =>
  roles.map((role) => ({ id: role.id, name: role.name, position: role.position, actions: role.actions }));

/** What the Permissions tab needs: the community's roles, the user's rank and actions, and the stored preset. */
export function useChannelPresetData(communityId: string, channelId: string, { enabled = true }: { enabled?: boolean } = {}): ChannelPresetData {
  const { user } = useCurrentUser();
  const owner = user?.role === 'OWNER';
  const rolesQuery = useQuery({ ...rolesControllerGetCommunityRolesOptions({ path: { communityId } }), enabled });
  const mineQuery = useQuery({ ...rolesControllerGetMyRolesForCommunityOptions({ path: { communityId } }), enabled });
  const overwritesQuery = useQuery({ ...channelPermissionsControllerGetOverwritesOptions({ path: { id: channelId } }), enabled });

  const roles = useMemo<PresetRole[]>(
    () => (rolesQuery.data ? presetRoles(rolesQuery.data.roles) : NO_ROLES),
    [rolesQuery.data],
  );
  const mine = mineQuery.data?.roles;
  const actor = useMemo<PresetActor>(() => {
    if (owner) return { bestPosition: null, held: 'all' };
    const list = mine ?? [];
    return {
      bestPosition: list.length > 0 ? Math.min(...list.map((role) => role.position)) : Number.MAX_SAFE_INTEGER,
      held: new Set(list.flatMap((role) => role.actions as string[])),
      roleIds: list.map((role) => role.id),
    };
  }, [owner, mine]);
  const overwrites = overwritesQuery.data?.overwrites ?? NO_OVERWRITES;
  const saved = overwritesQuery.data?.preset;
  const stored = useMemo<StoredDetected>(() => ({ ...detectEditorPreset(asRows(overwrites), roles, actor), saved }), [overwrites, roles, actor, saved]);
  const status =
    rolesQuery.isError || overwritesQuery.isError || mineQuery.isError
      ? 'error'
      : rolesQuery.isPending || overwritesQuery.isPending || mineQuery.isPending
        ? 'pending'
        : 'success';
  const { refetch: refetchRoles } = rolesQuery;
  const { refetch: refetchMine } = mineQuery;
  const { refetch: refetchOverwrites } = overwritesQuery;
  const refetch = useCallback(() => {
    void refetchRoles();
    void refetchMine();
    void refetchOverwrites();
  }, [refetchRoles, refetchMine, refetchOverwrites]);
  const reload = useCallback(async () => {
    const [{ data, isError }, list] = await Promise.all([refetchOverwrites(), refetchRoles()]);
    if (isError || !data || list.isError || !list.data) return null;
    const rows = asRows(data.overwrites);
    const now = presetRoles(list.data.roles);
    const stored = { ...detectEditorPreset(rows, now, actor), saved: data.preset };
    return { stored, revision: data.revision, isPrivate: data.isPrivate, rows, roles: now };
  }, [refetchOverwrites, refetchRoles, actor]);
  return {
    status,
    roles,
    actor,
    stored,
    overwrites,
    revision: overwritesQuery.data?.revision,
    isPrivate: overwritesQuery.data?.isPrivate,
    overridableActions: overwritesQuery.data?.overridableActions,
    keptOnListCount: overwritesQuery.data?.keptOnListCount,
    refetch,
    reload,
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Saving the editor

export interface ChannelBase {
  name: string;
  isPrivate: boolean;
  slowmodeSeconds: number;
  voiceBitrateKbps: number | null;
}

/** Which step of a save failed: the channel itself (name, privacy) or its permissions. */
export class ChannelSaveError extends Error {
  constructor(
    readonly step: 'channel' | 'permissions',
    readonly cause: unknown,
  ) {
    super(`Saving the channel failed at ${step}`);
    this.name = 'ChannelSaveError';
  }
}

/** Pure: the PATCH body for what changed from the name and slow mode the editor opened with, or null when nothing did. */
export function channelUpdateBody(
  draftName: string,
  baseName: string,
  draftSlowmodeSeconds = 0,
  baseSlowmodeSeconds = 0,
  draftVoiceBitrateKbps: number | null = null,
  baseVoiceBitrateKbps: number | null = null,
): UpdateChannelDto | null {
  const name = draftName.trim();
  const body: UpdateChannelDto = {};
  if (name !== baseName) body.name = name;
  if (draftSlowmodeSeconds !== baseSlowmodeSeconds) body.slowmodeSeconds = draftSlowmodeSeconds;
  if (draftVoiceBitrateKbps !== baseVoiceBitrateKbps) body.voiceBitrateKbps = draftVoiceBitrateKbps;
  return Object.keys(body).length === 0 ? null : body;
}

/** The overwrites half of a save. */
export interface PermissionsChange {
  preset: StoredPresetId;
  overwrites: PresetOverwrite[];
  /** The privacy, when it changes: saved with the overwrites. */
  isPrivate?: boolean;
  /** The privacy the draft started from: a save after it changed is refused (409). */
  expectedIsPrivate?: boolean;
}

/**
 * Saves the editor: one PATCH with what changed of the channel itself, then one PUT with the permissions, which
 * takes the privacy too, saved with them or not at all.
 * `onChannelSaved` tells the caller the first half went through, so a retry does not send it again.
 */
export function useSaveChannel(): {
  save(
    channelId: string,
    changes: { body: UpdateChannelDto | null; preset: PermissionsChange | null; expectedRevision?: string },
    onChannelSaved?: () => void,
  ): Promise<void>;
  saving: boolean;
} {
  const queryClient = useQueryClient();
  const update = useMutation({ ...channelsControllerUpdateMutation() });
  const replace = useMutation({ ...channelPermissionsControllerReplaceOverwritesMutation() });
  const { mutateAsync: patch } = update;
  const { mutateAsync: put } = replace;
  const save = useCallback(
    async (
      channelId: string,
      { body, preset, expectedRevision }: { body: UpdateChannelDto | null; preset: PermissionsChange | null; expectedRevision?: string },
      onChannelSaved?: () => void,
    ) => {
      try {
        if (body !== null) {
          try {
            await patch({ path: { id: channelId }, body });
          } catch (error) {
            throw new ChannelSaveError('channel', error);
          }
          onChannelSaved?.();
        }
        if (preset !== null) {
          try {
            await put({
              path: { id: channelId },
              // The shared builder's plain strings are the DTO's enum values.
              body: {
                preset: preset.preset,
                overwrites: preset.overwrites as ReplaceOverwriteInputDto[],
                // The set holds the View entries too.
                includesView: true,
                ...(preset.isPrivate === undefined ? {} : { isPrivate: preset.isPrivate }),
                ...(preset.expectedIsPrivate === undefined ? {} : { expectedIsPrivate: preset.expectedIsPrivate }),
                ...expectedRevisionField(expectedRevision),
              },
            });
          } catch (error) {
            throw new ChannelSaveError('permissions', error);
          }
        }
      } finally {
        invalidateChannelQueries(queryClient);
        if (preset !== null || body?.isPrivate !== undefined) invalidateChannelPermissionQueries(queryClient);
      }
    },
    [patch, put, queryClient],
  );
  return { save, saving: update.isPending || replace.isPending };
}

// ---------------------------------------------------------------------------------------------------------------
// Private channel members

export interface ChannelPerson {
  userId: string;
  name: string;
  username: string;
  avatarFileId: string | null;
}

const personFrom = (userId: string, user: { username: string; displayName: string | null; avatarUrl: string | null } | undefined): ChannelPerson => ({
  userId,
  name: user ? user.displayName || user.username : 'Unknown user',
  username: user?.username ?? '',
  avatarFileId: user?.avatarUrl ?? null,
});

const byName = (a: ChannelPerson, b: ChannelPerson) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' });

export function usePrivateChannelMembers(channelId: string | null): {
  members: ChannelPerson[];
  query: UseQueryResult<ChannelMembershipResponseDto[]>;
} {
  const query = useQuery({
    ...channelMembershipControllerFindAllForChannelOptions({ path: { channelId: channelId ?? '' } }),
    enabled: channelId !== null,
  });
  const { data } = query;
  const members = useMemo(() => (data ?? []).map((row) => personFrom(row.userId, row.user)).sort(byName), [data]);
  return { members, query: query as UseQueryResult<ChannelMembershipResponseDto[]> };
}

/** Pure: whether a person matches a search (name or username, ignoring case and accents). */
export function personMatches(person: Pick<ChannelPerson, 'name' | 'username'>, search: string): boolean {
  const fold = (text: string) =>
    text
      .normalize('NFD')
      .replace(/\p{Diacritic}/gu, '')
      .toLocaleLowerCase();
  const needle = fold(search.trim());
  return needle === '' || fold(person.name).includes(needle) || fold(person.username).includes(needle);
}

/** The community's members not in the channel yet, matching the search. */
export function useAddableMembers(
  communityId: string,
  inChannel: readonly ChannelPerson[],
  search: string,
  { enabled = true }: { enabled?: boolean } = {},
): { people: ChannelPerson[]; status: 'pending' | 'error' | 'success'; refetch(): void } {
  const query = useAllCommunityMembers(communityId, { enabled });
  const { data, refetch } = query;
  const people = useMemo(() => {
    const taken = new Set(inChannel.map((person) => person.userId));
    return (data ?? [])
      .filter((member) => !taken.has(member.userId))
      .map((member) => personFrom(member.userId, member.user))
      .filter((person) => personMatches(person, search))
      .sort(byName);
  }, [data, inChannel, search]);
  const retry = useCallback(() => void refetch(), [refetch]);
  return { people, status: query.status, refetch: retry };
}

export function useChannelMemberChanges(): { add(channelId: string, userId: string): Promise<void>; remove(channelId: string, userId: string): Promise<void> } {
  const queryClient = useQueryClient();
  const onSuccess = () => invalidateChannelMembershipQueries(queryClient);
  const { mutateAsync: create } = useMutation({ ...channelMembershipControllerCreateMutation(), onSuccess });
  const { mutateAsync: destroy } = useMutation({ ...channelMembershipControllerRemoveMutation(), onSuccess });
  const add = useCallback(
    async (channelId: string, userId: string) => {
      await create({ body: { channelId, userId } });
    },
    [create],
  );
  const remove = useCallback(
    async (channelId: string, userId: string) => {
      await destroy({ path: { channelId, userId } });
    },
    [destroy],
  );
  return { add, remove };
}

// ---------------------------------------------------------------------------------------------------------------
// Webhooks

/** The server's limit (`CreateWebhookDto`). */
export const WEBHOOK_NAME_MAX = 80;

/** Pure: what is wrong with a webhook's name, or null. */
export function webhookNameError(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed.length === 0) return 'Enter a name for the webhook.';
  if (trimmed.length > WEBHOOK_NAME_MAX) return `Use at most ${WEBHOOK_NAME_MAX} characters.`;
  return null;
}

export function useChannelWebhooks(
  channelId: string,
  { enabled = true }: { enabled?: boolean } = {},
): {
  webhooks: WebhookDto[];
  query: UseQueryResult<WebhookDto[]>;
  create(input: { name: string; avatarUrl: string }): Promise<string>;
  remove(webhookId: string): Promise<void>;
  creating: boolean;
} {
  const queryClient = useQueryClient();
  const query = useQuery({ ...webhooksControllerFindAllForChannelOptions({ path: { channelId } }), enabled });
  const invalidate = () => queryClient.invalidateQueries({ queryKey: webhooksControllerFindAllForChannelQueryKey({ path: { channelId } }) });
  // The create's result carries the secret URL: keep it out of the mutation cache, so it does not outlive the panel.
  const createMutation = useMutation({ ...webhooksControllerCreateMutation(), onSuccess: invalidate, gcTime: 0 });
  const { mutateAsync: createWebhook } = createMutation;
  const { mutateAsync: removeWebhook } = useMutation({ ...webhooksControllerRemoveMutation(), onSuccess: invalidate });
  // The secret URL comes back once, from the create: it is returned, never cached.
  const create = useCallback(
    async ({ name, avatarUrl }: { name: string; avatarUrl: string }) => {
      const created = await createWebhook({
        path: { channelId },
        body: { name: name.trim(), ...(avatarUrl.trim() ? { avatarUrl: avatarUrl.trim() } : {}) },
      });
      return created.url;
    },
    [channelId, createWebhook],
  );
  const remove = useCallback(
    async (webhookId: string) => {
      await removeWebhook({ path: { channelId, webhookId } });
    },
    [channelId, removeWebhook],
  );
  return { webhooks: query.data ?? [], query: query as UseQueryResult<WebhookDto[]>, create, remove, creating: createMutation.isPending };
}
