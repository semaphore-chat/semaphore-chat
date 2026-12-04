import { useQueries } from "@tanstack/react-query";
import { rolesControllerGetMyRolesForCommunityOptions } from "../api-client/@tanstack/react-query.gen";
import type { CommunityResponseDto } from "../api-client/types.gen";
import { RBAC_ACTIONS } from "../constants/rbacActions";
import { INSTANCE_ADMIN_ACTIONS } from "../data/adminRoles";
import { useMyInstanceRoles } from "../features/roles/useUserPermissions";
import { useCurrentUser } from "./useCurrentUser";

/**
 * The communities an invite of yours may target: where you hold CREATE_INVITE,
 * or every community when you hold full instance authority — the backend's own
 * rule (`invite.service.ts` `hasFullInstanceAuthority`); it refuses the whole
 * invite over any other. A community whose roles didn't load counts as one you
 * can't invite to: the invite still works.
 */
export function useInvitableCommunities(communities: CommunityResponseDto[], enabled: boolean) {
  const { user, isLoading: isLoadingUser } = useCurrentUser();
  const instanceRoles = useMyInstanceRoles();
  const held = new Set((instanceRoles.data?.roles ?? []).flatMap((role) => role.actions as string[]));
  const fullAuthority =
    user?.role === "OWNER" ||
    INSTANCE_ADMIN_ACTIONS.every((entry) => held.has(entry.action));
  const roleQueries = useQueries({
    queries: communities.map((community) => ({
      ...rolesControllerGetMyRolesForCommunityOptions({ path: { communityId: community.id } }),
      enabled: enabled && !fullAuthority,
    })),
  });
  return {
    invitable: communities.filter(
      (_, i) =>
        fullAuthority ||
        roleQueries[i]?.data?.roles.some((role) =>
          (role.actions as string[]).includes(RBAC_ACTIONS.CREATE_INVITE),
        ),
    ),
    isLoading:
      isLoadingUser ||
      instanceRoles.isLoading ||
      (!fullAuthority && roleQueries.some((query) => query.isLoading)),
  };
}
