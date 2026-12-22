import { OverwriteTarget, RbacActions } from '@prisma/client';

/**
 * Channel permission resolution: the pure core shared by the RBAC guard
 * (PermissionsService) and the effective-permissions endpoints, so the two
 * can never disagree. Design: docs/superpowers/plans/2026-10-04-channel-permissions-design.md
 */

/** Actions a channel overwrite may change. Everything else is community-scoped. */
export const CHANNEL_SCOPED_ACTIONS: ReadonlySet<RbacActions> = new Set([
  RbacActions.READ_CHANNEL,
  RbacActions.READ_MESSAGE,
  RbacActions.CREATE_MESSAGE,
  RbacActions.ATTACH_FILES,
  RbacActions.CREATE_REACTION,
  RbacActions.PIN_MESSAGE,
  RbacActions.UNPIN_MESSAGE,
  RbacActions.DELETE_ANY_MESSAGE,
  RbacActions.JOIN_CHANNEL,
  RbacActions.SPEAK,
  RbacActions.VIDEO,
  RbacActions.SCREEN_SHARE,
  RbacActions.MUTE_PARTICIPANT,
  RbacActions.CAPTURE_REPLAY,
  RbacActions.READ_SOUNDBOARD_SOUND,
]);

/**
 * Actions the overwrite API accepts. READ_CHANNEL ("View") is accepted on
 * ROLE rows only: the private switch is EVERYONE's View.
 */
export const OVERWRITABLE_ACTIONS: ReadonlySet<RbacActions> = new Set(
  [...CHANNEL_SCOPED_ACTIONS].filter(
    // Search, attachment downloads, notifications and live message delivery
    // check only view, so a READ_MESSAGE deny would not hide anything yet.
    (a) => a !== RbacActions.READ_MESSAGE,
  ),
);

/**
 * The product choices about who sees a channel. Read by canViewChannel and by
 * its query form (viewerWhere), so changing one here changes both.
 */
export const VIEW_RULES: {
  /** A role allowed View sees a private channel, history included. */
  roleAllowOpensPrivate: boolean;
  /** Someone on a private channel's member list sees it despite a role deny. */
  memberListBeatsRoleDeny: boolean;
} = {
  roleAllowOpensPrivate: true,
  memberListBeatsRoleDeny: true,
};

/**
 * What a community timeout takes away (anti-spam). Connecting to voice and
 * listening (JOIN_CHANNEL) stays; thread replies are CREATE_MESSAGE.
 */
export const TIMEOUT_BLOCKED_ACTIONS: ReadonlySet<RbacActions> = new Set([
  RbacActions.CREATE_MESSAGE,
  RbacActions.CREATE_REACTION,
  RbacActions.ATTACH_FILES,
  RbacActions.SPEAK,
  RbacActions.VIDEO,
  RbacActions.SCREEN_SHARE,
]);

/**
 * Lockout safeguard: holders of MANAGE_CHANNEL_PERMISSIONS can always use
 * these on a channel, even a private one they are not a member of, so no
 * overwrite or privacy setting can stop them fixing it.
 */
export const CHANNEL_MANAGEMENT_ACTIONS: ReadonlySet<RbacActions> = new Set([
  RbacActions.MANAGE_CHANNEL_PERMISSIONS,
]);

export interface OverwriteInput {
  targetType: OverwriteTarget;
  roleId: string | null;
  userId: string | null;
  allow: RbacActions[];
  deny: RbacActions[];
}

export interface ChannelPermissionInput {
  userId: string;
  /** Union of the user's community role actions. */
  baseActions: Iterable<RbacActions>;
  /** Ids of the user's community roles (only those with an overwrite matter). */
  roleIds: Iterable<string>;
  /** Whether the user is a member of the channel's community. */
  isCommunityMember: boolean;
  isPrivate: boolean;
  /** Whether the user has a ChannelMembership row (private channels). */
  hasChannelMembership: boolean;
  overwrites: OverwriteInput[];
  timedOut: boolean;
}

function channelScoped(actions: RbacActions[]): RbacActions[] {
  return actions.filter((a) => CHANNEL_SCOPED_ACTIONS.has(a));
}

function removeChannelScoped(set: Set<RbacActions>): void {
  for (const action of CHANNEL_SCOPED_ACTIONS) set.delete(action);
}

/**
 * Whether the user can see the channel at all: its name, id, metadata and
 * content. THE visibility rule; every listing, search, room join and
 * notification goes through it (via ChannelAccessService).
 *
 * A channel that isn't private starts visible, whether or not the user's
 * roles list READ_CHANNEL. Then, each step overriding the one before:
 * EVERYONE deny hides it; among the user's roles, any allow shows it, else any
 * deny hides it; being on a private channel's member list shows it; the
 * MEMBER row has the last word.
 */
export function canViewChannel(input: ChannelPermissionInput): boolean {
  if (!input.isCommunityMember) return false;
  const view = RbacActions.READ_CHANNEL;
  const roleIds = new Set(input.roleIds);
  const mine = input.overwrites.filter(
    (o) =>
      o.targetType === OverwriteTarget.ROLE &&
      o.roleId !== null &&
      roleIds.has(o.roleId),
  );
  const allowed = mine.some((o) => o.allow.includes(view));
  const denied = !allowed && mine.some((o) => o.deny.includes(view));

  // The API refuses an EVERYONE View row; one from elsewhere fails closed
  let visible =
    !input.isPrivate &&
    !input.overwrites.some(
      (o) =>
        o.targetType === OverwriteTarget.EVERYONE && o.deny.includes(view),
    );
  if (allowed) {
    visible = !input.isPrivate || VIEW_RULES.roleAllowOpensPrivate;
  } else if (denied) {
    visible = false;
  }
  if (input.isPrivate && input.hasChannelMembership) {
    visible = VIEW_RULES.memberListBeatsRoleDeny || !denied;
  }

  const member = input.overwrites.find(
    (o) => o.targetType === OverwriteTarget.MEMBER && o.userId === input.userId,
  );
  if (member?.deny.includes(view)) visible = false;
  if (member?.allow.includes(view)) visible = true;
  return visible;
}

/**
 * Whether every community member sees this channel, i.e. its events can go to
 * the community room. False for private channels and channels with any View
 * deny, whoever it is on.
 */
export function isVisibleToWholeCommunity(channel: {
  isPrivate: boolean;
  overwrites: OverwriteInput[];
}): boolean {
  if (channel.isPrivate) return false;
  return !channel.overwrites.some((o) =>
    o.deny.includes(RbacActions.READ_CHANNEL),
  );
}

/** The compact per-channel capability shape the frontend renders from. */
export interface ChannelCapabilities {
  view: boolean;
  post: boolean;
  attach: boolean;
  react: boolean;
  /** Thread replies follow CREATE_MESSAGE (no separate action in v1). */
  threadReply: boolean;
  /** Connect to voice and listen. A timeout keeps this. */
  connect: boolean;
  speak: boolean;
  video: boolean;
  share: boolean;
  managePermissions: boolean;
  /** Pin messages here (PIN_MESSAGE). */
  pin: boolean;
  /** Delete anyone's messages here (DELETE_ANY_MESSAGE). */
  deleteAny: boolean;
  /** Keep seeing the text of messages removed here (DELETE_ANY_MESSAGE). */
  seeRemoved: boolean;
}

export const ALL_CAPABILITIES: ChannelCapabilities = {
  view: true,
  post: true,
  attach: true,
  react: true,
  threadReply: true,
  connect: true,
  speak: true,
  video: true,
  share: true,
  managePermissions: true,
  pin: true,
  deleteAny: true,
  seeRemoved: true,
};

export function toCapabilities(
  input: ChannelPermissionInput,
): ChannelCapabilities {
  const view = canViewChannel(input);
  const effective = computeChannelActions(input);
  const base = new Set(input.baseActions);
  const has = (a: RbacActions) => view && effective.has(a);
  return {
    view,
    post: has(RbacActions.CREATE_MESSAGE),
    attach: has(RbacActions.ATTACH_FILES),
    react: has(RbacActions.CREATE_REACTION),
    threadReply: has(RbacActions.CREATE_MESSAGE),
    connect: has(RbacActions.JOIN_CHANNEL),
    speak: has(RbacActions.SPEAK),
    video: has(RbacActions.VIDEO),
    share: has(RbacActions.SCREEN_SHARE),
    pin: has(RbacActions.PIN_MESSAGE),
    deleteAny: has(RbacActions.DELETE_ANY_MESSAGE),
    // The same action as PermissionsService.canSeeRemovedMessages.
    seeRemoved: has(RbacActions.DELETE_ANY_MESSAGE),
    // Community-scoped: holds on every channel, visible or not (lockout safeguard).
    managePermissions: base.has(RbacActions.MANAGE_CHANNEL_PERMISSIONS),
  };
}

/**
 * The user's effective actions in a channel (community-scoped actions pass
 * through unchanged). Order:
 *
 *  1. base = union of community role actions
 *  2. EVERYONE overwrite: (base - deny) + allow
 *  3. ROLE overwrites of all the user's roles: (base - union deny) + union allow
 *     (any role's allow beats any role's deny)
 *  4. MEMBER overwrite: (base - deny) + allow   (data model only for now)
 *  5. view gate (canViewChannel): someone who can't see the channel has no
 *     channel-scoped action at all; someone who can keeps their roles'
 *     READ_CHANNEL
 *  6. timeout mask: TIMEOUT_BLOCKED_ACTIONS removed
 *
 * The instance OWNER bypass is applied by callers, before this runs.
 */
export function computeChannelActions(
  input: ChannelPermissionInput,
): Set<RbacActions> {
  const effective = computeOverwrites(new Set(input.baseActions), input);

  if (!canViewChannel(input)) {
    removeChannelScoped(effective);
  } else if (new Set(input.baseActions).has(RbacActions.READ_CHANNEL)) {
    // A listed member sees the channel despite a role deny: they can open it
    effective.add(RbacActions.READ_CHANNEL);
  }

  if (input.timedOut) {
    for (const action of TIMEOUT_BLOCKED_ACTIONS) effective.delete(action);
  }

  return effective;
}

export interface PostingRole {
  id: string;
  name: string;
  position: number;
  actions: RbacActions[];
}

/**
 * Names of the roles whose holders can post in a channel: CREATE_MESSAGE
 * after the channel's EVERYONE overwrite and the role's own ROLE overwrite
 * are applied to the role's actions. Ordered by rank (lowest position
 * first). For the read-only notice ("only Moderators can post").
 */
export function postingRoleNames(
  roles: readonly PostingRole[],
  overwrites: OverwriteInput[],
): string[] {
  // Per-member overwrites say nothing about a role
  const roleLevel = overwrites.filter(
    (o) => o.targetType !== OverwriteTarget.MEMBER,
  );
  return [...roles]
    .sort((a, b) => a.position - b.position || a.name.localeCompare(b.name))
    .filter((role) => {
      const own = roleLevel.find((o) => o.roleId === role.id);
      // A role that can't see the channel can't post in it
      return !(
        own?.deny.includes(RbacActions.READ_CHANNEL) &&
        !own.allow.includes(RbacActions.READ_CHANNEL)
      );
    })
    .filter((role) =>
      computeOverwrites(new Set(role.actions), {
        userId: '',
        baseActions: role.actions,
        roleIds: [role.id],
        isCommunityMember: true,
        isPrivate: false,
        hasChannelMembership: false,
        overwrites: roleLevel,
        timedOut: false,
      }).has(RbacActions.CREATE_MESSAGE),
    )
    .map((role) => role.name);
}

/**
 * What a holder of only `role` gets in a channel with these (EVERYONE and
 * ROLE) overwrites. Used to judge whether an overwrite change takes
 * anything away from a role.
 */
export function effectiveForRole(
  role: { id: string; actions: RbacActions[] },
  overwrites: OverwriteInput[],
): Set<RbacActions> {
  return effectiveForRoleSet([role], overwrites);
}

/**
 * What a user holding exactly `roles` gets in a channel with `overwrites`
 * (role/everyone overwrites only; no privacy, membership or timeout). Used
 * to judge an overwrite change by its effect on real users' role sets.
 */
export function effectiveForRoleSet(
  roles: readonly { id: string; actions: RbacActions[] }[],
  overwrites: OverwriteInput[],
): Set<RbacActions> {
  const actions = roles.flatMap((r) => r.actions);
  return computeOverwrites(new Set(actions), {
    userId: '',
    baseActions: actions,
    roleIds: roles.map((r) => r.id),
    isCommunityMember: true,
    isPrivate: false,
    hasChannelMembership: false,
    overwrites: overwrites.filter(
      (o) => o.targetType !== OverwriteTarget.MEMBER,
    ),
    timedOut: false,
  });
}

/** Applies EVERYONE, then ROLE, then MEMBER overwrites to `effective`. */
function computeOverwrites(
  effective: Set<RbacActions>,
  input: ChannelPermissionInput,
): Set<RbacActions> {
  const apply = (deny: RbacActions[], allow: RbacActions[]) => {
    for (const action of channelScoped(deny)) effective.delete(action);
    for (const action of channelScoped(allow)) effective.add(action);
  };

  const everyone = input.overwrites.find(
    (o) => o.targetType === OverwriteTarget.EVERYONE,
  );
  if (everyone) apply(everyone.deny, everyone.allow);

  const roleIds = new Set(input.roleIds);
  const roleOverwrites = input.overwrites.filter(
    (o) =>
      o.targetType === OverwriteTarget.ROLE &&
      o.roleId !== null &&
      roleIds.has(o.roleId),
  );
  if (roleOverwrites.length > 0) {
    apply(
      roleOverwrites.flatMap((o) => o.deny),
      roleOverwrites.flatMap((o) => o.allow),
    );
  }

  const member = input.overwrites.find(
    (o) => o.targetType === OverwriteTarget.MEMBER && o.userId === input.userId,
  );
  if (member) apply(member.deny, member.allow);

  return effective;
}

/**
 * Whether `required` is granted on a channel. Adds the view gate for
 * community-scoped actions (someone who can't see a channel can't act on it
 * at all) and its one exception, the lockout safeguard for channel managers.
 */
export function channelActionsGranted(
  input: ChannelPermissionInput,
  required: RbacActions[],
): boolean {
  const base = new Set(input.baseActions);
  if (!canViewChannel(input)) {
    const managing =
      base.has(RbacActions.MANAGE_CHANNEL_PERMISSIONS) &&
      required.every((a) => CHANNEL_MANAGEMENT_ACTIONS.has(a));
    if (!managing) return false;
  }
  const effective = computeChannelActions(input);
  return required.every((a) => effective.has(a));
}
