/**
 * The first step for a person with no conversations and in no community, in the inbox (as the classic Home's
 * `NewUserNextStep`): create a community if they may, else ask an admin or join with an invite (in Communities).
 */
import type { JSX, ReactNode } from 'react';
import { useNavigate } from 'react-router-dom';
import { Button, Stack, Text } from '../../../../kit';
import { useCreateCommunityPermission } from '../../../../data/communitySettings';
import { useNoConversations } from '../../../../data/inbox';
import { useMyCommunities } from '../../../../data/myCommunities';
import { COMMUNITIES_PATH } from '../../../loungeRoutes';

/** Whether to show it (only once all of it is known), and whether they may create a community. */
export function useFirstStep(): { show: boolean; canCreate: boolean } {
  const { communities, status } = useMyCommunities();
  const noConversations = useNoConversations();
  const { allowed, ready } = useCreateCommunityPermission();
  return { show: noConversations && status === 'success' && communities.length === 0 && ready, canCreate: allowed };
}

export function FirstStep({
  canCreate,
  as,
  children,
}: {
  canCreate: boolean;
  /** The heading: the screen's `h1` in the centre, an `h3` under the inbox's title in the list. */
  as: 'h1' | 'h3';
  /** More actions, after the step's own. */
  children?: ReactNode;
}): JSX.Element {
  const navigate = useNavigate();
  return (
    <Stack gap="xs" align="start">
      <Text variant={as === 'h1' ? 'title' : 'section'} as={as}>
        You&apos;re not in any communities yet
      </Text>
      <Text tone="secondary" as="p">
        {canCreate
          ? 'Communities hold your channels and voice rooms. Create one and invite people to it.'
          : 'Ask an admin of this server to add you to a community, or join one with an invite link. You can still send direct messages in the meantime.'}
      </Text>
      <Stack direction="row" gap="sm" wrap>
        {canCreate && (
          <Button variant="primary" onClick={() => void navigate('/community/create')}>
            Create a community
          </Button>
        )}
        <Button variant={canCreate ? 'soft' : 'primary'} onClick={() => void navigate(COMMUNITIES_PATH)}>
          Open communities
        </Button>
        {children}
      </Stack>
    </Stack>
  );
}
