/** A role given or taken can change who sees a channel: the viewer lists and the channel list refetch. */
import { describe, expect, it, vi } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { handleRoleAssigned, handleRoleUnassigned } from '../../socket-hub/handlers/roleHandlers';
import { handleChannelPermissionsUpdated } from '../../socket-hub/handlers/communityHandlers';

const invalidated = (run: (client: QueryClient) => void) => {
  const client = new QueryClient();
  const spy = vi.spyOn(client, 'invalidateQueries');
  run(client);
  return spy.mock.calls.map(([filters]) => (filters?.queryKey?.[0] as { _id: string })._id);
};

describe('viewer lists follow role and permission events', () => {
  it.each([
    ['assigned', handleRoleAssigned],
    ['unassigned', handleRoleUnassigned],
  ])('role %s', (_name, handler) => {
    const ids = invalidated((client) => handler({} as never, client));
    expect(ids).toContain('membershipControllerFindViewersForChannel');
    expect(ids).toContain('channelsControllerFindAllForCommunity');
  });

  it('permissions updated', () => {
    const ids = invalidated((client) => handleChannelPermissionsUpdated({ channelId: 'ch-1' } as never, client));
    expect(ids).toContain('membershipControllerFindViewersForChannel');
  });
});
