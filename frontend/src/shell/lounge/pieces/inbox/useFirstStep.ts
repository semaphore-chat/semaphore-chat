import { useCreateCommunityPermission } from '../../../../data/communitySettings';
import { useNoConversations } from '../../../../data/inbox';
import { useMyCommunities } from '../../../../data/myCommunities';

/** Whether to show the inbox's first step (only once all of it is known), and whether they may create a community. */
export function useFirstStep(): { show: boolean; canCreate: boolean } {
  const { communities, status } = useMyCommunities();
  const noConversations = useNoConversations();
  const { allowed, ready } = useCreateCommunityPermission();
  return { show: noConversations && status === 'success' && communities.length === 0 && ready, canCreate: allowed };
}
