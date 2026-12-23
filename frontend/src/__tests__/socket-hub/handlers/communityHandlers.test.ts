import { describe, it, expect, vi } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import {
  handleChannelsReordered,
  handleChannelPermissionsUpdated,
  handleCommunityDeleted,
  handleMemberAddedToCommunity,
  handleMemberLeftCommunity,
  handlePrivateChannelAdded,
  handlePrivateChannelRemoved,
} from '../../../socket-hub/handlers/communityHandlers';
import { LAST_COMMUNITY_KEY } from '../../../utils/lastCommunity';

describe('communityHandlers', () => {
  it('invalidates communityControllerFindAllMine queries', () => {
    const queryClient = new QueryClient();
    const spy = vi.spyOn(queryClient, 'invalidateQueries');

    handleMemberAddedToCommunity({ communityId: 'c1', userId: 'u1' }, queryClient);

    expect(spy).toHaveBeenCalledWith({
      queryKey: [{ _id: 'communityControllerFindAllMine' }],
    });
  });

  it('drops the community when the user left it, without a toast, and refetches its own queries', () => {
    const queryClient = new QueryClient();
    const spy = vi.spyOn(queryClient, 'invalidateQueries');

    handleMemberLeftCommunity({ communityId: 'c1', userId: 'u1' }, queryClient);

    expect(spy).toHaveBeenCalledTimes(3);
    expect(spy).toHaveBeenCalledWith({
      queryKey: [{ _id: 'communityControllerFindAllMine' }],
    });
    // A tab still on the community's screens turns to "not a member".
    expect(spy).toHaveBeenCalledWith({
      queryKey: [{ _id: 'communityControllerFindOne', path: { id: 'c1' } }],
    });
    expect(spy).toHaveBeenCalledWith({
      queryKey: [{ _id: 'channelsControllerFindAllForCommunity', path: { communityId: 'c1' } }],
    });
  });

  it('MEMBER_LEFT_COMMUNITY forgets the remembered last community only when it is the one left', () => {
    const queryClient = new QueryClient();
    localStorage.setItem(LAST_COMMUNITY_KEY, 'c2');
    handleMemberLeftCommunity({ communityId: 'c1', userId: 'u1' }, queryClient);
    expect(localStorage.getItem(LAST_COMMUNITY_KEY)).toBe('c2');

    localStorage.setItem(LAST_COMMUNITY_KEY, 'c1');
    handleMemberLeftCommunity({ communityId: 'c1', userId: 'u1' }, queryClient);
    expect(localStorage.getItem(LAST_COMMUNITY_KEY)).toBeNull();
  });

  it('MEMBER_LEFT_COMMUNITY hangs up a call in the community left, not one elsewhere', () => {
    const queryClient = new QueryClient();
    const leaveCall = vi.fn();

    handleMemberLeftCommunity({ communityId: 'c1', userId: 'u1' }, queryClient, { activeChannelCommunityId: 'c2', leaveCall });
    expect(leaveCall).not.toHaveBeenCalled();

    handleMemberLeftCommunity({ communityId: 'c1', userId: 'u1' }, queryClient, { activeChannelCommunityId: 'c1', leaveCall });
    expect(leaveCall).toHaveBeenCalledTimes(1);
  });

  it('refetches the channel list and channel permissions when overwrites change', () => {
    const queryClient = new QueryClient();
    const spy = vi.spyOn(queryClient, 'invalidateQueries');

    handleChannelPermissionsUpdated({ communityId: 'c1', channelId: 'ch1' }, queryClient);

    expect(spy).toHaveBeenCalledWith({
      queryKey: [{ _id: 'channelsControllerFindOne', path: { id: 'ch1' } }],
    });

    const keys = spy.mock.calls.map(
      (call) => (call[0] as { queryKey: [{ _id: string }] }).queryKey[0]._id,
    );
    expect(keys).toEqual(
      expect.arrayContaining([
        'channelsControllerFindAllForCommunity',
        // carries the channel's `preset`, which the composer notice reads
        'channelsControllerFindOne',
        'channelPermissionsControllerGetMyCommunityChannelPermissions',
        'channelPermissionsControllerGetMyChannelPermissions',
        'channelPermissionsControllerListChannelPermissions',
        'channelPermissionsControllerGetOverwrites',
      ]),
    );
  });

  // Overrides carry MUTE_PARTICIPANT, so `canModerate` can flip with them.
  it('reads voice presence again for the changed channel alone', () => {
    const queryClient = new QueryClient();
    const spy = vi.spyOn(queryClient, 'invalidateQueries');

    handleChannelPermissionsUpdated({ communityId: 'c1', channelId: 'ch1' }, queryClient);

    const presence = spy.mock.calls
      .map((call) => (call[0] as { queryKey: [{ _id: string; path?: unknown }] }).queryKey[0])
      .filter((key) => key._id === 'voicePresenceControllerGetChannelPresence');
    expect(presence).toEqual([{ _id: 'voicePresenceControllerGetChannelPresence', path: { channelId: 'ch1' } }]);
  });

  it('CHANNELS_REORDERED refetches the user\'s own list instead of replacing it with the payload', () => {
    // The payload carries only channels the whole community sees, so writing
    // it into the cache would drop the user's private channels.
    const queryClient = new QueryClient();
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries');
    const setData = vi.spyOn(queryClient, 'setQueryData');

    handleChannelsReordered({ communityId: 'c1', channels: [] }, queryClient);

    expect(invalidate).toHaveBeenCalledWith({
      queryKey: [{ _id: 'channelsControllerFindAllForCommunity' }],
    });
    expect(setData).not.toHaveBeenCalled();
  });

  describe.each([
    ['handlePrivateChannelAdded', handlePrivateChannelAdded],
    ['handlePrivateChannelRemoved', handlePrivateChannelRemoved],
  ])('%s', (_name, handler) => {
    it('refetches the channel list, mentionable channels and effective permissions', () => {
      const queryClient = new QueryClient();
      const spy = vi.spyOn(queryClient, 'invalidateQueries');

      handler({ communityId: 'c1', channelId: 'ch1' }, queryClient);

      expect(spy).toHaveBeenCalledWith({
        queryKey: [
          {
            _id: 'channelsControllerFindAllForCommunity',
            path: { communityId: 'c1' },
          },
        ],
      });
      expect(spy).toHaveBeenCalledWith({
        queryKey: [{ _id: 'channelsControllerGetMentionableChannels' }],
      });
      expect(spy).toHaveBeenCalledWith({
        queryKey: [
          { _id: 'channelPermissionsControllerGetMyCommunityChannelPermissions' },
        ],
      });
      expect(spy).toHaveBeenCalledWith({
        queryKey: [
          { _id: 'channelPermissionsControllerGetMyChannelPermissions' },
        ],
      });
      expect(spy).toHaveBeenCalledWith({
        queryKey: [
          { _id: 'channelPermissionsControllerListChannelPermissions' },
        ],
      });
      expect(spy).toHaveBeenCalledWith({
        queryKey: [
          { _id: 'channelPermissionsControllerGetOverwrites' },
        ],
      });
      expect(spy).toHaveBeenCalledTimes(6);
    });
  });

  it('COMMUNITY_DELETED leaves a call in that community', () => {
    const queryClient = new QueryClient();
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries');
    const leaveCall = vi.fn();

    handleCommunityDeleted({ communityId: 'c1' }, queryClient, {
      activeChannelCommunityId: 'c1',
      leaveCall,
    });

    expect(invalidate).toHaveBeenCalledWith({
      queryKey: [{ _id: 'communityControllerFindAllMine' }],
    });
    expect(leaveCall).toHaveBeenCalledTimes(1);
  });

  it('COMMUNITY_DELETED does not hang up a call in another community', () => {
    const queryClient = new QueryClient();
    const leaveCall = vi.fn();

    handleCommunityDeleted({ communityId: 'c1' }, queryClient, {
      activeChannelCommunityId: 'c2',
      leaveCall,
    });

    expect(leaveCall).not.toHaveBeenCalled();
  });
});
