/**
 * Community settings > Private channels (shell/lounge/screens/communitySettings/PrivateChannelsSection.tsx): a refused
 * removal shows the server's own message in the confirm dialog.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { PrivateChannelsSection } from '../../../../../shell/lounge/screens/communitySettings/PrivateChannelsSection';
import type { ChannelAdminRights } from '../../../../../data/channelAdmin';

const { remove } = vi.hoisted(() => ({ remove: vi.fn() }));

vi.mock('../../../../../hooks/useAuthenticatedImage', () => ({
  useAuthenticatedImage: () => ({ blobUrl: null }),
}));

vi.mock('../../../../../data/channels', () => ({
  useCommunityChannels: () => ({
    text: [
      {
        id: 'ch-1',
        name: 'clips',
        communityId: 'community-1',
        type: 'TEXT',
        isPrivate: true,
        createdAt: '2026-01-01T00:00:00.000Z',
        position: 0,
        slowmodeSeconds: 0,
        preset: 'NORMAL',
      },
    ],
    voice: [],
    query: { isPending: false, isError: false, refetch: () => {} },
  }),
}));

vi.mock('../../../../../data/channelAdmin', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../../data/channelAdmin')>();
  return {
    ...actual,
    usePrivateChannelMembers: () => ({
      members: [{ userId: 'u-1', name: 'Ada', username: 'ada', avatarFileId: null }],
      query: { isPending: false, isError: false, isSuccess: true, refetch: () => {} },
    }),
    useChannelMemberChanges: () => ({ add: async () => {}, remove }),
  };
});

const RIGHTS: ChannelAdminRights = {
  create: false,
  update: false,
  remove: false,
  addMember: false,
  removeMember: true,
  webhooks: false,
};

describe('PrivateChannelsSection', () => {
  it("shows the server's message when removing a member is refused", async () => {
    remove.mockRejectedValueOnce({ statusCode: 403, message: 'Only moderators can remove members.' });
    const { user } = renderWithProviders(
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <PrivateChannelsSection communityId="community-1" rights={RIGHTS} />
      </KitProvider>,
    );

    await user.click(await screen.findByRole('button', { name: 'Remove Ada' }));
    await user.click(screen.getByRole('button', { name: 'Remove' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('Only moderators can remove members.');
  });
});
