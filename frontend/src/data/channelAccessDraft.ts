/**
 * The new design's channel permissions draft (#1306): a preset choice or the advanced editor's raw rows, plus who
 * may see the channel (role View entries). The rules are the shared ones (`@semaphore-chat/shared`), so what an editor
 * blocks here is what the server would refuse. Pure and headless.
 */
import {
  CHANNEL_ACTIONS,
  lockFor,
  mergeView,
  presetDenies,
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
import {
  buildDraft,
  detectEditorPreset,
  presetChanged,
  presetDraftFrom,
  selectableRole,
  type PresetActor,
  type PresetBase,
  type PresetDraft,
  type StoredDetected,
} from './channelAdmin';

export const VIEW = 'READ_CHANNEL';

export interface AccessDraft extends PresetDraft {
  /** Role View allows and denies as drafted. */
  view: PresetOverwrite[];
  /** Set by the advanced editor or a merge: the whole drafted set, in place of the preset choice. */
  rows?: PresetOverwrite[];
}

export const accessDraftFrom = (stored: DetectedPreset, storedRows: readonly PresetOverwrite[]): AccessDraft => ({
  ...presetDraftFrom(stored),
  view: splitView(storedRows).view,
});

/** The draft after the advanced editor made `rows`: the simple page shows what they amount to. */
export const accessDraftFromRows = (rows: PresetOverwrite[], roles: readonly PresetRole[], actor: PresetActor): AccessDraft => ({
  ...presetDraftFrom(detectEditorPreset(rows, roles, actor)),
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

/** Without the rows of roles that have been deleted: the server refuses them. */
const ofRoles = (rows: readonly PresetOverwrite[], roles: readonly PresetRole[]) =>
  rows.filter((row) => row.targetType !== 'ROLE' || roles.some((role) => role.id === row.roleId));

/**
 * The partial allows of the stored set, added back to a rebuild of the same preset: the builder gave them to the
 * author's role and those above, which this user's rank may not reach.
 */
function withStoredPartialAllows(built: readonly PresetOverwrite[], storedRows: readonly PresetOverwrite[], denies: readonly string[]): PresetOverwrite[] {
  const missing = splitView(storedRows).rows.filter(
    (row) => row.targetType === 'ROLE' && row.allow.length < denies.length && !built.some((b) => b.roleId === row.roleId),
  );
  return [...built, ...missing];
}

/** The set a save of this draft would write. */
export function draftSet(
  draft: AccessDraft,
  stored: StoredDetected,
  storedRows: readonly PresetOverwrite[],
  roles: readonly PresetRole[],
  actor: PresetActor,
): DraftSet {
  // A save that leaves what the preset covers as it is keeps the stored preset value
  const named = (set: DraftSet): DraftSet =>
    stored.saved && sameRows(splitView(set.rows).rows, splitView(ofRoles(storedRows, roles)).rows) ? { ...set, preset: stored.saved } : set;
  if (draft.rows) {
    const kept = withKeptAllows(ofRoles(draft.rows, roles), storedRows, roles, channelActor(actor));
    return named({ ...kept, preset: detectEditorPreset(kept.rows, roles, actor).preset });
  }
  const built = presetChanged(draft, stored) ? buildDraft(draft, roles, actor) : null;
  if (built === null) {
    // The preset is as stored: keep its rows exactly, with the drafted View entries
    return named({ rows: ofRoles(mergeView(storedRows, draft.view), roles), preset: stored.preset, keptRoleIds: [] });
  }
  const rows =
    built.preset === stored.preset && built.preset !== 'NORMAL'
      ? withStoredPartialAllows(built.overwrites, storedRows, presetDenies(built.preset, false))
      : built.overwrites;
  return named({ rows: ofRoles(mergeView(rows, draft.view), roles), preset: built.preset, keptRoleIds: [] });
}

export function accessChanged(draft: AccessDraft, stored: DetectedPreset, storedRows: readonly PresetOverwrite[], roles: readonly PresetRole[], actor: PresetActor): boolean {
  if (draft.rows) return !sameRows(draftSet(draft, stored, storedRows, roles, actor).rows, ofRoles(storedRows, roles));
  return presetChanged(draft, stored) || !sameRows(draft.view, splitView(storedRows).view);
}

const targetOf = (row: PresetOverwrite): OverwriteTargetRef =>
  row.targetType === 'ROLE' ? { targetType: 'ROLE', roleId: row.roleId! } : { targetType: 'EVERYONE' };

/** `theirs` with what `mine` changed from `base`, one action of one target at a time (inherit is a value too). */
function mergeRows(
  base: readonly PresetOverwrite[],
  mine: readonly PresetOverwrite[],
  theirs: readonly PresetOverwrite[],
  roles: readonly PresetRole[],
): PresetOverwrite[] {
  let result = [...theirs];
  for (const row of [...base, ...mine]) {
    const target = targetOf(row);
    // A deleted role is in neither the list nor what is stored; a stored row stays even if the list lags
    if (target.targetType === 'ROLE' && !roles.some((role) => role.id === target.roleId) && !theirs.some((r) => r.roleId === target.roleId)) continue;
    for (const action of [...row.allow, ...row.deny]) {
      const state = stateOf(mine, target, action);
      if (state !== stateOf(base, target, action)) result = withState(result, target, action, state);
    }
  }
  return result;
}

/**
 * What the user chose, to merge: an advanced draft's own rows; for a preset pick, what the preset writes, without
 * the allows it gives roles at or above the user by itself ("kept automatically") that were not stored before.
 * `draftSet` adds the ones still needed again, judged against what is stored by then.
 */
function chosenRows(draft: AccessDraft, from: PresetBase & { roles: readonly PresetRole[] }, actor: PresetActor): PresetOverwrite[] {
  if (draft.rows) return ofRoles(draft.rows, from.roles);
  const was = from.rows ?? [];
  return draftSet(draft, from.stored, was, from.roles, actor).rows.map((row) => {
    const role = from.roles.find((entry) => entry.id === row.roleId);
    if (!role || selectableRole(role, actor)) return row;
    return { ...row, allow: row.allow.filter((action) => action === VIEW || stateOf(was, targetOf(row), action) === 'allow') };
  });
}

/**
 * The draft moved onto what is now stored (after a 409), so neither side's change is lost: where the draft differs
 * from what it started from it wins, and everything else is as stored now. With nothing of the user's left, it is
 * the stored set, unchanged. (The Private switch is merged the same way by the editor, which holds it apart.)
 */
export function rebaseDraft(
  draft: AccessDraft,
  from: PresetBase & { roles: readonly PresetRole[] },
  to: PresetBase & { roles: readonly PresetRole[] },
  actor: PresetActor,
): AccessDraft {
  const was = from.rows ?? [];
  const now = to.rows ?? [];
  const merged = mergeRows(ofRoles(was, from.roles), chosenRows(draft, from, actor), now, to.roles);
  return sameRows(merged, now) ? accessDraftFrom(to.stored, now) : accessDraftFromRows(merged, to.roles, actor);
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
    // Privacy only decides View: the server judges every other action by the roles alone
    if (stateOf(storedRows, target, action) === 'allow' && !resultForRole(role, without, action === VIEW && isPrivate).includes(action)) {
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

/**
 * The roles at or above the actor that need an allow for a newly drafted deny on a lower role to be saved: someone
 * holding one of them and that role would lose the action, which the server refuses. None when the lower role does
 * not have the action under the stored rows (nothing to lose, and an allow would give something new). Holders of the
 * top role are exempt.
 */
export function rolesAboveToAllow(context: LockContext, rows: readonly PresetOverwrite[], role: PresetRole, action: string): PresetRole[] {
  const { actor, roles, storedRows, isPrivate } = context;
  const best = actor.bestPosition;
  const target: OverwriteTargetRef = { targetType: 'ROLE', roleId: role.id };
  if (best === null || role.position <= best || roles.every((r) => r.position >= best)) return [];
  const was = stateOf(storedRows, target, action);
  if (was === 'deny' || stateOf(rows, target, action) !== 'deny') return [];
  // Privacy only decides View (as in `controlLock`)
  if (!resultForRole(role, storedRows, action === VIEW && isPrivate).includes(action)) return [];
  return roles
    .filter(
      (r) =>
        r.position <= best &&
        stateOf(rows, { targetType: 'ROLE', roleId: r.id }, action) !== 'allow' &&
        !storedRows.some((row) => row.roleId === r.id && row.deny.length > 0),
    )
    .sort((a, b) => a.position - b.position);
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

export const nameList = (names: readonly string[]) =>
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
