/**
 * Whether the reader blocked the other member of a 1:1 DM (#1259): the composer gives way to a notice with Unblock
 * and the call buttons are off, as Discord. Group DMs never count (they keep working), and neither does a channel.
 *
 * It reads the DM group (the same query as the header and the composer, so no extra request) and then
 * `GET /users/blocked/:userId` for the partner. Block, unblock and the `userBlocksChanged` socket event (a block made
 * on another device) all refetch it through `invalidateBlockedQueries`. Whether the partner blocked the reader is
 * never known here: the server only refuses the send (`DM_BLOCKED`), and the failed row says so without naming who.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useQuery } from '@tanstack/react-query';
import { userControllerIsUserBlockedOptions } from '../../api-client/@tanstack/react-query.gen';
import { useCurrentUser } from '../../hooks/useCurrentUser';
import { useDmGroup } from '../../hooks/useDmGroup';
import { getDmOtherUser } from '../../utils/dmHelpers';

type DmGroupLike = Parameters<typeof getDmOtherUser>[0];

/** The other member of a 1:1 DM (never a group DM), or undefined while the group or the reader is unknown. */
export function dmPartnerId(group: DmGroupLike, me: string | undefined): string | undefined {
  if (me === undefined) return undefined;
  return getDmOtherUser(group, me)?.id;
}

/** The DM's partner the reader blocked, or null (not blocked, a group DM, no DM, or not known yet). */
export function useDmBlockedPartner(dmGroupId: string | undefined): { partnerId: string } | null {
  const { data: group } = useDmGroup(dmGroupId);
  const { user } = useCurrentUser();
  const partnerId = dmGroupId ? dmPartnerId(group, user?.id) : undefined;
  const { data } = useQuery({
    ...userControllerIsUserBlockedOptions({ path: { userId: partnerId ?? '' } }),
    enabled: partnerId !== undefined,
  });
  return partnerId !== undefined && data?.blocked === true ? { partnerId } : null;
}
