/**
 * The rules the per-channel allow / inherit / deny editors draw from. Pure,
 * so every client applies the same ones; the Rust client mirrors them and
 * reads the same fixture (`__fixtures__/overwrites.json`).
 *
 * The server (channel-permissions.service.ts) stays the authority: these say
 * what it would refuse, so an editor can block it up front.
 *
 * `READ_CHANNEL` ("View") is only accepted by servers that list it in
 * `overridableActions`. Positions follow the backend: a LOWER position is a
 * HIGHER rank.
 *
 * Only an editor needs these; the row operations the presets share are in
 * `channel-overwrites.ts`, so that the web's first load does not carry them.
 */
import type { PresetOverwrite, PresetRole } from './channel-presets';
import { isTarget, VIEW, withState, type OverrideState, type OverwriteTargetRef } from './channel-overwrites';

export interface ChannelActionGroup {
  id: 'general' | 'chat' | 'voice';
  label: string;
  /** Shown only on voice channels. */
  voiceOnly: boolean;
  actions: readonly string[];
}

/** The actions an editor offers, in order. */
export const CHANNEL_ACTION_GROUPS: readonly ChannelActionGroup[] = [
  { id: 'general', label: 'General', voiceOnly: false, actions: ['READ_CHANNEL'] },
  {
    id: 'chat',
    label: 'Chat',
    voiceOnly: false,
    actions: [
      'CREATE_MESSAGE',
      'ATTACH_FILES',
      'CREATE_REACTION',
      'PIN_MESSAGE',
      'UNPIN_MESSAGE',
      'DELETE_ANY_MESSAGE',
    ],
  },
  {
    id: 'voice',
    label: 'Voice',
    voiceOnly: true,
    actions: ['JOIN_CHANNEL', 'SPEAK', 'VIDEO', 'SCREEN_SHARE', 'MUTE_PARTICIPANT', 'CAPTURE_REPLAY'],
  },
];

/**
 * The actions the engine resolves per channel. Which of them a server accepts
 * in an override is `overridableActions`.
 */
export const CHANNEL_ACTIONS: readonly string[] = [
  ...CHANNEL_ACTION_GROUPS.flatMap((g) => g.actions),
  'READ_MESSAGE',
  'READ_SOUNDBOARD_SOUND',
];

/** The person editing. */
export interface ChannelActor {
  /** Union of their community role actions. */
  actions: readonly string[];
  /** Their highest rank (lowest position); null for the instance owner. */
  bestPosition: number | null;
}

export type LockReason =
  /** "You need {action} to change this." */
  | 'MISSING_ACTION'
  /** "Only people who can see this channel can change who sees it." */
  | 'CANNOT_VIEW'
  /** "Only someone above this role can change it." */
  | 'HIGHER_ROLE_HAS_DENY'
  /** "You can't deny this to a role at or above yours." */
  | 'HIGHER_ROLE_DENY';

export interface Lock {
  blocked: OverrideState[];
  reason: LockReason;
}

export interface LockInput {
  actor: ChannelActor;
  target: { targetType: 'EVERYONE' } | { targetType: 'ROLE'; roleId: string; position: number };
  action: string;
  rows: readonly PresetOverwrite[];
  /** Whether the actor can see the channel now. */
  canView: boolean;
}

/** Null, or which states the actor may not choose for this action, and why. */
export function lockFor({ actor, target, action, rows, canView }: LockInput): Lock | null {
  if (actor.bestPosition === null) return null;
  const all: OverrideState[] = ['allow', 'inherit', 'deny'];
  if (!actor.actions.includes(action)) return { blocked: all, reason: 'MISSING_ACTION' };
  if (action === VIEW && !canView) return { blocked: all, reason: 'CANNOT_VIEW' };
  if (target.targetType === 'ROLE' && target.position <= actor.bestPosition) {
    if (rows.some((r) => isTarget(r, target) && r.deny.length > 0)) {
      return { blocked: all, reason: 'HIGHER_ROLE_HAS_DENY' };
    }
    return { blocked: ['deny'], reason: 'HIGHER_ROLE_DENY' };
  }
  return null;
}

/**
 * Adds an allow to each role at or above the actor that would newly lose an
 * action through an @everyone deny in `rows`, compared with `stored` (the
 * rows the server has): the server refuses a save that would take it from
 * someone holding that role. A loss that is already stored stays, and so
 * does an allow this edit removed (the server decides whether that one is
 * accepted). Roles with a deny of their own are left alone (the actor may not
 * change those rows), and so are actions the actor does not hold (they could
 * not have added that deny).
 */
export function withKeptAllows(
  rows: readonly PresetOverwrite[],
  stored: readonly PresetOverwrite[],
  roles: readonly PresetRole[],
  actor: ChannelActor,
): { rows: PresetOverwrite[]; keptRoleIds: string[] } {
  let result = [...rows];
  const keptRoleIds: string[] = [];
  const best = actor.bestPosition;
  const denies = (rows.find((r) => r.targetType === 'EVERYONE')?.deny ?? []).filter((a) =>
    actor.actions.includes(a),
  );
  if (best === null || denies.length === 0) return { rows: result, keptRoleIds };

  const everyone = stored.find((r) => r.targetType === 'EVERYONE');
  const above = roles
    .filter((r) => r.position <= best)
    .sort((a, b) => a.position - b.position || a.id.localeCompare(b.id));
  for (const role of above) {
    const target: OverwriteTargetRef = { targetType: 'ROLE', roleId: role.id };
    const own = result.find((r) => isTarget(r, target));
    if (own?.deny.length) continue;
    const before = stored.find((r) => isTarget(r, target));
    // Had it through the stored rows without an allow of the role's own
    const lost = denies.filter(
      (a) =>
        !own?.allow.includes(a) &&
        !before?.allow.includes(a) &&
        !before?.deny.includes(a) &&
        (everyone?.allow.includes(a) || (role.actions.includes(a) && !everyone?.deny.includes(a))),
    );
    if (lost.length === 0) continue;
    for (const action of lost) result = withState(result, target, action, 'allow');
    keptRoleIds.push(role.id);
  }
  return { rows: result, keptRoleIds };
}

/**
 * The channel actions someone holding only `role` gets with these rows.
 * `READ_CHANNEL` is in it when they can see the channel; when they can't,
 * it is empty. A private channel is seen only through a View allow (the
 * member list is not considered).
 */
export function resultForRole(
  role: { id: string; actions: readonly string[] },
  rows: readonly PresetOverwrite[],
  isPrivate: boolean,
): string[] {
  const everyone = rows.find((r) => r.targetType === 'EVERYONE');
  const own = rows.find((r) => isTarget(r, { targetType: 'ROLE', roleId: role.id }));

  let visible = !isPrivate && !everyone?.deny.includes(VIEW);
  if (own?.allow.includes(VIEW)) visible = true;
  else if (own?.deny.includes(VIEW)) visible = false;
  if (!visible) return [];

  const result = new Set(role.actions.filter((a) => CHANNEL_ACTIONS.includes(a)));
  for (const row of [everyone, own]) {
    row?.deny.forEach((a) => result.delete(a));
    row?.allow.forEach((a) => result.add(a));
  }
  result.add(VIEW);
  return CHANNEL_ACTIONS.filter((a) => result.has(a));
}
