/**
 * The new design's channel permissions draft (#1306): a preset choice or the advanced editor's raw rows, plus who
 * may see the channel (role View entries). The rules are the shared ones (`@semaphore-chat/shared`), so what an editor
 * blocks here is what the server would refuse. Pure and headless.
 */
import {
  CHANNEL_ACTIONS,
  detectPreset,
  lockFor,
  mergeView,
  resultForRole,
  splitView,
  stateOf,
  withKeptAllows,
  withState,
  type ChannelActor,
  type DetectedPreset,
  type LockReason,
  type OverrideState,
  type OverwriteTargetRef,
  type PresetOverwrite,
  type PresetRole,
  type StoredPresetId,
} from '@semaphore-chat/shared';
import { ACTION_LABELS, type RbacAction } from '../constants/rbacActions';
import { buildDraft, presetChanged, presetDraftFrom, type PresetActor, type PresetDraft } from './channelAdmin';

export const VIEW = 'READ_CHANNEL';

export interface AccessDraft extends PresetDraft {
  /** Role View allows and denies as drafted. */
  view: PresetOverwrite[];
  /** Set by the advanced editor: the whole drafted set, in place of the preset choice. */
  rows?: PresetOverwrite[];
}

export const accessDraftFrom = (stored: DetectedPreset, storedRows: readonly PresetOverwrite[]): AccessDraft => ({
  ...presetDraftFrom(stored),
  view: splitView(storedRows).view,
});

/** The draft after the advanced editor made `rows`: the simple page shows what they amount to. */
export const accessDraftFromRows = (rows: PresetOverwrite[]): AccessDraft => ({
  ...presetDraftFrom(detectPreset(rows)),
  view: splitView(rows).view,
  rows,
});

export const channelActor = (actor: PresetActor): ChannelActor => ({
  actions: actor.held === 'all' ? CHANNEL_ACTIONS : [...actor.held],
  bestPosition: actor.bestPosition,
});

const rowKey = (row: PresetOverwrite) =>
  `${row.targetType}:${row.roleId ?? ''}:${[...row.allow].sort().join()}:${[...row.deny].sort().join()}`;

/** Whether two sets say the same, whatever their order. */
export const sameRows = (a: readonly PresetOverwrite[], b: readonly PresetOverwrite[]) =>
  a.map(rowKey).sort().join('|') === b.map(rowKey).sort().join('|');

export interface DraftSet {
  rows: PresetOverwrite[];
  preset: StoredPresetId;
  /** Roles that got an allow so the save doesn't take something from them. */
  keptRoleIds: string[];
}

/** The set a save of this draft would write. */
export function draftSet(
  draft: AccessDraft,
  stored: DetectedPreset,
  storedRows: readonly PresetOverwrite[],
  roles: readonly PresetRole[],
  actor: PresetActor,
): DraftSet {
  if (draft.rows) {
    const kept = withKeptAllows(draft.rows, storedRows, roles, channelActor(actor));
    return { ...kept, preset: detectPreset(kept.rows).preset };
  }
  const built = presetChanged(draft, stored) ? buildDraft(draft, roles, actor) : null;
  if (built === null) {
    // The preset is as stored: keep its rows exactly, with the drafted View entries
    return { rows: mergeView(storedRows, draft.view), preset: stored.preset, keptRoleIds: [] };
  }
  return { rows: mergeView(built.overwrites, draft.view), preset: built.preset, keptRoleIds: [] };
}

export function accessChanged(draft: AccessDraft, stored: DetectedPreset, storedRows: readonly PresetOverwrite[], roles: readonly PresetRole[], actor: PresetActor): boolean {
  if (draft.rows) return !sameRows(draftSet(draft, stored, storedRows, roles, actor).rows, storedRows);
  return presetChanged(draft, stored) || !sameRows(draft.view, splitView(storedRows).view);
}

// ---------------------------------------------------------------------------------------------------------------
// Locks

export interface ControlLock {
  disabled: boolean;
  blocked: ('allow' | 'deny')[];
  reason?: string;
}

const UNLOCKED: ControlLock = { disabled: false, blocked: [] };

export const channelActionLabel = (action: string) =>
  action === VIEW ? 'View channel' : (ACTION_LABELS[action as RbacAction] ?? action);

function reasonText(reason: LockReason, action: string): string {
  switch (reason) {
    case 'MISSING_ACTION':
      return `You need the "${channelActionLabel(action)}" permission to change this.`;
    case 'CANNOT_VIEW':
      return 'Only people who can see this channel can change who sees it.';
    case 'HIGHER_ROLE_HAS_DENY':
      return 'Only someone above this role can change it.';
    case 'HIGHER_ROLE_DENY':
      return "You can't deny this to a role at or above yours.";
  }
}

export interface LockContext {
  actor: PresetActor;
  roles: readonly PresetRole[];
  storedRows: readonly PresetOverwrite[];
  /** Whether the actor sees the channel now. */
  canView: boolean;
  /** Whether the channel is private as drafted. */
  isPrivate: boolean;
}

/**
 * What the actor may not do with one action of one target, and why. On top of the shared `lockFor`: an allow on a
 * role at or above the actor that is the only thing giving it that action can't be taken away (the server refuses to
 * strip people ranked at or above you; holders of the top role are exempt).
 */
export function controlLock(context: LockContext, role: PresetRole | null, action: string): ControlLock {
  const { actor, roles, storedRows, canView, isPrivate } = context;
  const who = channelActor(actor);
  const lock = lockFor({
    actor: who,
    target: role === null ? { targetType: 'EVERYONE' } : { targetType: 'ROLE', roleId: role.id, position: role.position },
    action,
    rows: storedRows,
    canView,
  });
  if (lock && lock.blocked.length === 3) return { disabled: true, blocked: [], reason: reasonText(lock.reason, action) };

  const best = actor.bestPosition;
  const isTop = best !== null && roles.every((r) => r.position >= best);
  if (role !== null && best !== null && !isTop && role.position <= best) {
    const target: OverwriteTargetRef = { targetType: 'ROLE', roleId: role.id };
    const without = withState(storedRows, target, action, 'inherit');
    if (stateOf(storedRows, target, action) === 'allow' && !resultForRole(role, without, isPrivate).includes(action)) {
      return { disabled: true, blocked: [], reason: 'Only someone above this role can take this away.' };
    }
  }
  if (!lock) return UNLOCKED;
  return {
    disabled: false,
    blocked: lock.blocked.filter((state): state is 'allow' | 'deny' => state !== 'inherit'),
    reason: reasonText(lock.reason, action),
  };
}

/** What a role gets if this action is left to inherit: the words under its Inherit. */
export function inheritedOutcome(role: PresetRole, rows: readonly PresetOverwrite[], action: string, isPrivate: boolean): string {
  const without = withState(rows, { targetType: 'ROLE', roleId: role.id }, action, 'inherit');
  return resultForRole(role, without, isPrivate).includes(action) ? 'Inherit: allowed' : 'Inherit: not allowed';
}

export function setRowState(rows: readonly PresetOverwrite[], role: PresetRole | null, action: string, state: OverrideState) {
  return withState(rows, role === null ? { targetType: 'EVERYONE' } : { targetType: 'ROLE', roleId: role.id }, action, state);
}

// ---------------------------------------------------------------------------------------------------------------
// Who sees it

/**
 * Whether the save would leave the person saving unable to see the channel (the server refuses that). `onList`: they
 * are on the private channel's member list.
 */
export function hidesFromActor(input: {
  rows: readonly PresetOverwrite[];
  isPrivate: boolean;
  actorRoleIds: readonly string[];
  onList: boolean;
  owner: boolean;
}): boolean {
  const { rows, isPrivate, actorRoleIds, onList, owner } = input;
  if (owner || (isPrivate && onList)) return false;
  const mine = actorRoleIds.map((roleId) => stateOf(rows, { targetType: 'ROLE', roleId }, VIEW));
  if (mine.includes('allow')) return false;
  return isPrivate || mine.includes('deny');
}

const nameList = (names: readonly string[]) =>
  names.length < 2 ? (names[0] ?? '') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;

/** Plain words for who sees a channel with these rows. */
export function audienceText(rows: readonly PresetOverwrite[], isPrivate: boolean, roles: readonly Pick<PresetRole, 'id' | 'name'>[]): string {
  const named = (state: OverrideState) =>
    nameList(roles.filter((role) => stateOf(rows, { targetType: 'ROLE', roleId: role.id }, VIEW) === state).map((role) => role.name));
  const allowed = named('allow');
  if (isPrivate) {
    return allowed
      ? `Only people added in Private channels and people with ${allowed} can see this channel.`
      : 'Only people added in Private channels can see this channel.';
  }
  const denied = named('deny');
  if (!denied) return 'Everyone in the community can see this channel.';
  const still = allowed ? ` People who also have ${allowed} still see it.` : '';
  return `Everyone in the community can see this channel, except people with ${denied}.${still}`;
}
