/**
 * Who the reader may kick, time out or ban, one person at a time, by the server's rules (`ModerationService`): the
 * permission (`KICK_USER`, `TIMEOUT_USER`, `BAN_USER`), never yourself, never the instance owner, and a role strictly
 * above theirs (a lower position). The instance owner passes all but "yourself". Kick and time out need them to be a
 * member. Lifting a timeout needs only `TIMEOUT_USER` and not being yourself. Who set a timeout is the server's `canLift` on its status.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useQuery } from '@tanstack/react-query';
import {
  membershipControllerFindOneOptions,
  moderationControllerGetTimeoutStatusOptions,
  rolesControllerGetMyRolesForCommunityOptions,
  userControllerGetUserByIdOptions,
} from '../api-client/@tanstack/react-query.gen';
import { RBAC_ACTIONS } from '../constants/rbacActions';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { getHttpStatus } from '../utils/httpError';

export interface ModerationOptions {
  kick: boolean;
  timeout: boolean;
  ban: boolean;
  /** Lifting a timeout they are under: no rank rule against them (who set it is the server's to check). */
  removeTimeout: boolean;
  /** Your role is above theirs (or you are the instance owner): not yourself, not the owner. */
  outranks: boolean;
}

export const NO_MODERATION: ModerationOptions = Object.freeze({
  kick: false,
  timeout: false,
  ban: false,
  removeTimeout: false,
  outranks: false,
});

/** A role's place: the lowest position is the highest rank; with no role, below everyone. */
export function bestPosition(roles: readonly { position: number }[]): number {
  return roles.reduce((best, role) => Math.min(best, role.position), Number.MAX_SAFE_INTEGER);
}

export interface ModerationFacts {
  isSelf: boolean;
  meIsOwner: boolean;
  /** The reader's roles in the community. */
  myRoles: readonly { position: number; actions: readonly string[] }[];
  /** The other person's roles; null when they aren't a member. */
  theirRoles: readonly { position: number }[] | null;
  theyAreOwner: boolean;
}

/** The permissions held, before looking at the other person. */
export function heldModeration(meIsOwner: boolean, myRoles: ModerationFacts['myRoles']): Pick<ModerationOptions, 'kick' | 'timeout' | 'ban'> {
  const holds = (action: string) => meIsOwner || myRoles.some((role) => role.actions.includes(action));
  return { kick: holds(RBAC_ACTIONS.KICK_USER), timeout: holds(RBAC_ACTIONS.TIMEOUT_USER), ban: holds(RBAC_ACTIONS.BAN_USER) };
}

/** Pure: what the reader may do to one person. */
export function moderationOptions({ isSelf, meIsOwner, myRoles, theirRoles, theyAreOwner }: ModerationFacts): ModerationOptions {
  if (isSelf) return NO_MODERATION;
  const held = heldModeration(meIsOwner, myRoles);
  const removeTimeout = held.timeout;
  if (!meIsOwner) {
    const mine = bestPosition(myRoles);
    if (theyAreOwner || mine === Number.MAX_SAFE_INTEGER || mine >= bestPosition(theirRoles ?? [])) {
      return { ...NO_MODERATION, removeTimeout };
    }
  }
  const member = theirRoles !== null;
  return { kick: member && held.kick, timeout: member && held.timeout, ban: held.ban, removeTimeout, outranks: true };
}

export interface MemberModeration {
  /** `loading` and `error` only for a reader who could moderate someone. */
  status: 'loading' | 'error' | 'ready';
  options: ModerationOptions;
  /** They are timed out now: "Remove timeout" stands in for "Time out". */
  timedOut: boolean;
}

const NOTHING: MemberModeration = { status: 'ready', options: NO_MODERATION, timedOut: false };

/** What the reader may do to `userId` in the community, asked while `enabled` (a menu that is open). */
export function useMemberModeration(communityId: string | null, userId: string, enabled: boolean): MemberModeration {
  const { user: me } = useCurrentUser();
  const community = communityId ?? '';
  const asks = enabled && community !== '' && userId !== '' && me !== undefined && me.id !== userId;
  const meIsOwner = me?.role === 'OWNER';
  const mine = useQuery({
    ...rolesControllerGetMyRolesForCommunityOptions({ path: { communityId: community } }),
    enabled: asks && !meIsOwner,
  });
  const myRoles = mine.data?.roles ?? [];
  const held = heldModeration(meIsOwner, myRoles);
  const mayAny = asks && (held.kick || held.timeout || held.ban);
  const membership = useQuery({
    ...membershipControllerFindOneOptions({ path: { communityId: community, userId } }),
    enabled: mayAny,
    retry: false,
  });
  const them = useQuery({ ...userControllerGetUserByIdOptions({ path: { id: userId } }), enabled: mayAny });
  const notMember = membership.isError && getHttpStatus(membership.error) === 404;
  const known = mayAny && them.data !== undefined && (notMember || membership.data !== undefined);
  const options = known
    ? moderationOptions({
        isSelf: false,
        meIsOwner,
        myRoles,
        theirRoles: notMember ? null : (membership.data?.roles ?? []),
        theyAreOwner: them.data?.role === 'OWNER',
      })
    : NO_MODERATION;
  const timeout = useQuery({
    ...moderationControllerGetTimeoutStatusOptions({ path: { communityId: community, userId } }),
    enabled: options.removeTimeout,
    retry: false,
  });

  if (!asks) return NOTHING;
  if (!meIsOwner && mine.isPending) return { ...NOTHING, status: 'loading' };
  if (!mayAny) return NOTHING;
  if (them.isError || (membership.isError && !notMember)) return { ...NOTHING, status: 'error' };
  if (!known || (options.removeTimeout && timeout.isPending)) return { ...NOTHING, status: 'loading' };
  // Who set it decides too, and only the server knows that (absent: the reader can't time people out, and the server refuses).
  const removeTimeout = options.removeTimeout && timeout.data?.canLift !== false;
  return { status: 'ready', options: { ...options, removeTimeout }, timedOut: timeout.data?.isTimedOut === true };
}

/**
 * The same rules over a list that already holds each person's roles (Community settings > Members), so a row with
 * nothing to offer has no menu button. Stable per community and reader.
 */
export function useModerationRank(
  communityId: string,
): (target: { userId: string; roles?: readonly { position: number }[]; instanceRole?: string }) => ModerationOptions {
  const { user: me } = useCurrentUser();
  const meIsOwner = me?.role === 'OWNER';
  const mine = useQuery({
    ...rolesControllerGetMyRolesForCommunityOptions({ path: { communityId } }),
    enabled: communityId !== '' && me !== undefined && !meIsOwner,
  });
  const myRoles = mine.data?.roles;
  const myId = me?.id;
  return useCallback(
    ({ userId, roles = [], instanceRole }) =>
      moderationOptions({
        isSelf: myId === undefined || myId === userId,
        meIsOwner,
        myRoles: myRoles ?? [],
        theirRoles: roles,
        theyAreOwner: instanceRole === 'OWNER',
      }),
    [myId, meIsOwner, myRoles],
  );
}
