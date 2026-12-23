/**
 * A community's role styles (#1285): who holds a coloured role (their name's colour) or a role that is shown
 * separately (their group in the member list). The server lists only such roles, highest rank first (position,
 * then id), so the first one a person holds wins, for each of the two on its own. Kept live by the role and
 * moderation socket handlers (`socket-hub/handlers/roleStylesCache.ts`).
 *
 * An older server has no such endpoint (404) and someone without READ_MEMBER gets 403: nobody has a colour, and the
 * answer is not asked again until a reconnect or a role event.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useQuery } from '@tanstack/react-query';
import { rolesControllerGetRoleStylesOptions } from '../api-client/@tanstack/react-query.gen';
import type { CommunityRoleStylesDto, RoleStyleDto } from '../api-client/types.gen';
import { getHttpStatus } from '../utils/httpError';

export interface RoleStyles {
  /** Highest rank first. */
  roles: readonly RoleStyleDto[];
  /** The stored colour (`#rrggbb`) of the person's highest coloured role; never drawn as is (`useRoleColour`). */
  colourOf(userId: string): string | null;
  /** The highest coloured role they hold. */
  colourRoleOf(userId: string): RoleStyleDto | null;
  /** The highest role they hold that is shown separately. */
  groupOf(userId: string): RoleStyleDto | null;
}

const indexed = new WeakMap<CommunityRoleStylesDto, RoleStyles>();
const NONE: CommunityRoleStylesDto = { roles: [] };

/** One index per response, however many rows ask. */
export function indexRoleStyles(answer: CommunityRoleStylesDto): RoleStyles {
  // Anything else a server or a proxy answers with a 200 (an app's HTML page) is no styles, not a crash.
  const data = Array.isArray(answer?.roles) ? answer : NONE;
  const known = indexed.get(data);
  if (known) return known;
  const roles = data.roles;
  const colours = new Map<string, RoleStyleDto>();
  const groups = new Map<string, RoleStyleDto>();
  for (const role of roles) {
    for (const userId of role.userIds) {
      if (role.colour && !colours.has(userId)) colours.set(userId, role);
      if (role.hoist && !groups.has(userId)) groups.set(userId, role);
    }
  }
  const styles: RoleStyles = {
    roles,
    colourOf: (userId) => colours.get(userId)?.colour ?? null,
    colourRoleOf: (userId) => colours.get(userId) ?? null,
    groupOf: (userId) => groups.get(userId) ?? null,
  };
  indexed.set(data, styles);
  return styles;
}

/**
 * A 404 or a 403 is not asked again when the list is opened again; anything else was passing and is. For a query with
 * no answer only: one with data is asked by its staleness.
 */
export function retryOnMountUnlessRefused(query: { state: { error: unknown } }): boolean {
  const status = getHttpStatus(query.state.error);
  return status !== 403 && status !== 404;
}

/** Retry once what a retry can fix (network, 5xx); a 4xx is the answer. */
export function retryUnlessClientError(failureCount: number, error: unknown): boolean {
  if (failureCount >= 1) return false;
  const status = getHttpStatus(error);
  return status === undefined || status >= 500;
}

function roleStylesOptions(communityId: string) {
  return {
    ...rolesControllerGetRoleStylesOptions({ path: { communityId } }),
    // Events keep it right; a reconnect invalidates it.
    staleTime: Infinity,
    retry: retryUnlessClientError,
    retryOnMount: retryOnMountUnlessRefused,
    refetchOnWindowFocus: false as const,
  };
}

/** The community's styles; `styles` is undefined until they load, and stays so when they cannot be read. */
export function useRoleStyles(communityId: string | undefined, enabled = true) {
  const query = useQuery({
    ...roleStylesOptions(communityId ?? ''),
    enabled: enabled && !!communityId,
    select: indexRoleStyles,
  });
  // The first load only: a later retry of a failed one must not take a drawn list back to its skeleton.
  return { styles: query.data, isPending: !query.isFetched && query.fetchStatus === 'fetching' };
}

/**
 * The stored name colour of one person in a community, for a row of a message list: the row renders again only when
 * this string changes. No community (a DM) or no person (a webhook): none.
 */
export function useAuthorColour(communityId: string | undefined, userId: string | null | undefined): string | null {
  const { data } = useQuery({
    ...roleStylesOptions(communityId ?? ''),
    enabled: !!communityId && !!userId,
    select: (styles: CommunityRoleStylesDto) => indexRoleStyles(styles).colourOf(userId ?? ''),
  });
  return communityId && userId ? (data ?? null) : null;
}
