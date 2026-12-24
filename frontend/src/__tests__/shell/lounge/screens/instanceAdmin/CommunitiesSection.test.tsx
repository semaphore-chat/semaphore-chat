/**
 * Instance admin > Communities (shell/lounge/screens/instanceAdmin/CommunitiesSection.tsx): the list, the force-delete
 * question and its call and error, and the permission gates.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, within } from '@testing-library/react';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { CommunitiesSection } from '../../../../../shell/lounge/screens/instanceAdmin/CommunitiesSection';
import type { AdminCommunitiesRights } from '../../../../../data/instanceAdmin';
import type { CommunityStatsDto } from '../../../../../api-client/types.gen';

const RIGHTS: AdminCommunitiesRights = { read: true, remove: true };

const community = (overrides: Partial<CommunityStatsDto> = {}): CommunityStatsDto => ({
  id: 'c-1',
  name: 'Couch Co-op',
  description: 'Weeknight games.',
  avatar: null,
  banner: null,
  createdAt: '2026-01-01T00:00:00.000Z',
  memberCount: 12,
  channelCount: 4,
  ...overrides,
});

const m = vi.hoisted(() => ({ remove: vi.fn(), query: vi.fn() }));

vi.mock('../../../../../data/adminCommunities', () => ({
  useAdminCommunities: () => m.query(),
  useForceRemoveCommunity: () => ({ remove: m.remove, removing: false }),
}));

vi.mock('../../../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));

const render = (rights: AdminCommunitiesRights = RIGHTS) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <CommunitiesSection rights={rights} onBack={() => {}} />
    </KitProvider>,
  );

describe('CommunitiesSection', () => {
  it('lists the communities with their counts', () => {
    m.query.mockReturnValue({ communities: [community()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render();
    expect(screen.getByText('Couch Co-op')).toBeInTheDocument();
    expect(screen.getByText('Weeknight games.')).toBeInTheDocument();
    expect(screen.getByText('12')).toBeInTheDocument();
  });

  it('force-deletes a community once its name is typed', async () => {
    m.remove.mockResolvedValue(undefined);
    m.query.mockReturnValue({ communities: [community()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Delete Couch Co-op' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Couch Co-op?' });
    const confirm = within(dialog).getByRole('button', { name: 'Delete community' });
    const name = within(dialog).getByRole('textbox', { name: /Community name/ });
    await user.type(name, 'Couch');
    await user.click(confirm);
    expect(m.remove).not.toHaveBeenCalled();
    await user.type(name, ' Co-op');
    await user.click(confirm);
    expect(m.remove).toHaveBeenCalledWith('c-1');
  });

  it("shows the server's message when the delete is refused", async () => {
    m.remove.mockRejectedValue({ statusCode: 403, message: 'Only an instance admin may delete this community.' });
    m.query.mockReturnValue({ communities: [community()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Delete Couch Co-op' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Couch Co-op?' });
    await user.type(within(dialog).getByRole('textbox', { name: /Community name/ }), 'Couch Co-op');
    await user.click(within(dialog).getByRole('button', { name: 'Delete community' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Only an instance admin may delete this community.');
  });

  it('offers no Delete without DELETE_COMMUNITY', () => {
    m.query.mockReturnValue({ communities: [community()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render({ read: true, remove: false });
    expect(screen.queryByRole('button', { name: 'Delete Couch Co-op' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Open Couch Co-op' })).toBeInTheDocument();
  });

  it('an empty search says so', () => {
    m.query.mockReturnValue({ communities: [], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render();
    expect(screen.getByText('This instance has no communities yet.')).toBeInTheDocument();
  });

  it('a user without READ_ALL_COMMUNITIES gets the no-access notice', () => {
    m.query.mockReturnValue({ communities: [], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render({ read: false, remove: false });
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
  });
});
