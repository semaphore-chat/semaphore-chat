import { describe, expect, it } from 'vitest';
import { QueryClient, QueryObserver } from '@tanstack/react-query';
import { handleRoleAssigned, handleRoleDeleted, handleRoleUnassigned, handleRoleUpdated } from '../../../socket-hub/handlers/roleHandlers';
import { handleMemberLeftCommunity } from '../../../socket-hub/handlers/communityHandlers';
import { handleUserBanned, handleUserKicked } from '../../../socket-hub/handlers/moderationHandlers';
import { moderationControllerGetTimeoutStatusQueryKey } from '../../../api-client/@tanstack/react-query.gen';

const HANDLERS = { handleRoleAssigned, handleRoleUnassigned, handleRoleUpdated, handleRoleDeleted, handleUserBanned, handleUserKicked, handleMemberLeftCommunity };

/** A mounted status query that counts its requests. */
async function watched(client: QueryClient, communityId: string, userId: string, status: object) {
  const count = { requests: 0 };
  const observer = new QueryObserver(client, {
    queryKey: moderationControllerGetTimeoutStatusQueryKey({ path: { communityId, userId } }),
    queryFn: () => {
      count.requests += 1;
      return Promise.resolve(status as never);
    },
    staleTime: Infinity,
  });
  observer.subscribe(() => undefined);
  await new Promise((resolve) => setTimeout(resolve, 0));
  return count;
}

describe('timeout statuses after a role, member or ban change', () => {
  it.each(Object.entries(HANDLERS))('%s reads again only the ones timed out now, in that community', async (_name, handle) => {
    const client = new QueryClient();
    const timedOut = await watched(client, 'c-1', 'bob', { isTimedOut: true, expiresAt: '2999-01-01T00:00:00Z' });
    const free = await watched(client, 'c-1', 'pat', { isTimedOut: false });
    const over = await watched(client, 'c-1', 'sam', { isTimedOut: true, expiresAt: '2000-01-01T00:00:00Z' });
    const elsewhere = await watched(client, 'c-2', 'bob', { isTimedOut: true });

    handle({ communityId: 'c-1', userId: 'admin', roleId: 'r', roleName: 'r' } as never, client, undefined as never);
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect([timedOut, free, over, elsewhere].map((c) => c.requests)).toEqual([2, 1, 1, 1]);
  });
});
