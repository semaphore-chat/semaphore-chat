/**
 * Instance admin > Invites (shell/lounge/screens/instanceAdmin/InvitesSection.tsx): the list with its states, the
 * filters, creating an invite (with its community selection), deleting one, and the permission gates.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { InvitesSection } from '../../../../../shell/lounge/screens/instanceAdmin/InvitesSection';
import type { AdminInvite } from '../../../../../data/adminInvites';
import type { AdminInvitesRights } from '../../../../../data/instanceAdmin';

const RIGHTS: AdminInvitesRights = { read: true, create: true, remove: true };

const invite = (overrides: Partial<AdminInvite> = {}): AdminInvite => ({
  id: 'i-1',
  code: 'abc123',
  uses: 2,
  maxUses: 10,
  validUntil: null,
  createdAt: new Date('2026-01-01T00:00:00.000Z'),
  disabled: false,
  creatorName: 'Ada',
  communityIds: ['c-1'],
  state: 'active',
  usage: 'partial',
  ...overrides,
});

const m = vi.hoisted(() => ({
  create: vi.fn(),
  remove: vi.fn(),
  invites: vi.fn(),
}));

vi.mock('../../../../../data/adminInvites', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../../data/adminInvites')>();
  return {
    ...actual,
    useInstanceInvites: (...args: unknown[]) => m.invites(...args),
    useInviteTargets: () => ({
      communities: [
        { id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00.000Z' },
        { id: 'c-2', name: 'Book Club', description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00.000Z' },
      ],
      invitable: [
        { id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00.000Z' },
      ],
      loading: false,
    }),
    useCreateInstanceInvite: () => ({ create: m.create, creating: false }),
    useDeleteInstanceInvite: () => ({ remove: m.remove, removing: false }),
  };
});

vi.mock('../../../../../utils/clipboard', () => ({ copyToClipboard: vi.fn().mockResolvedValue(undefined) }));

const render = (rights: AdminInvitesRights = RIGHTS) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <InvitesSection rights={rights} onBack={() => {}} />
    </KitProvider>,
  );

const query = (overrides: Record<string, unknown> = {}) => ({
  isPending: false,
  isError: false,
  refetch: vi.fn(),
  ...overrides,
});

describe('InvitesSection', () => {
  it('lists invites with plain state, uses and auto-join names', () => {
    m.invites.mockReturnValue({ invites: [invite()], query: query() });
    render();
    expect(screen.getByText('abc123')).toBeInTheDocument();
    expect(screen.getByText('2 of 10 uses')).toBeInTheDocument();
    expect(screen.getAllByText('Active').length).toBeGreaterThan(0);
    expect(screen.getAllByText(/Couch Co-op/).length).toBeGreaterThan(0);
  });

  it('filters by status', async () => {
    m.invites.mockReturnValue({
      invites: [invite(), invite({ id: 'i-2', code: 'old999', state: 'expired', usage: 'partial' })],
      query: query(),
    });
    const { user } = render();
    await user.click(screen.getByRole('combobox', { name: 'Status' }));
    await user.click(await screen.findByRole('option', { name: 'Expired' }));
    expect(screen.queryByText('abc123')).toBeNull();
    expect(screen.getByText('old999')).toBeInTheDocument();
  });

  it('deletes an invite after the question', async () => {
    m.remove.mockResolvedValue(undefined);
    m.invites.mockReturnValue({ invites: [invite()], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Delete invite abc123' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete invite abc123?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete invite' }));
    expect(m.remove).toHaveBeenCalledWith('abc123');
  });

  it("shows the server's message when the delete is refused", async () => {
    m.remove.mockRejectedValue({ statusCode: 403, message: 'You cannot delete that invite.' });
    m.invites.mockReturnValue({ invites: [invite()], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Delete invite abc123' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete invite abc123?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete invite' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('You cannot delete that invite.');
  });

  it('creates an invite with the chosen uses, expiry and community', async () => {
    m.create.mockResolvedValue('n3wL1nk');
    m.invites.mockReturnValue({ invites: [], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Create invite' }));
    const dialog = await screen.findByRole('dialog', { name: 'Create instance invite' });
    await user.type(within(dialog).getByLabelText('Max uses'), '5');
    await user.click(within(dialog).getByRole('button', { name: 'Create invite' }));
    expect(m.create).toHaveBeenCalledWith({ maxUses: 5, validForMs: 604_800_000, communityIds: ['c-1'] });
    expect(await screen.findByRole('dialog', { name: 'Your invite link' })).toBeInTheDocument();
  });

  it('disables the communities the server would refuse, and clears ticks when reopened', async () => {
    m.invites.mockReturnValue({ invites: [], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Create invite' }));
    let dialog = await screen.findByRole('dialog', { name: 'Create instance invite' });
    expect(within(dialog).getByRole('checkbox', { name: 'Couch Co-op' })).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: 'Book Club' })).toBeDisabled();
    await user.click(within(dialog).getByRole('checkbox', { name: 'Couch Co-op' }));
    expect(within(dialog).getByRole('checkbox', { name: 'Couch Co-op' })).not.toBeChecked();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await user.click(screen.getByRole('button', { name: 'Create invite' }));
    dialog = await screen.findByRole('dialog', { name: 'Create instance invite' });
    expect(within(dialog).getByRole('checkbox', { name: 'Couch Co-op' })).toBeChecked();
  });

  it('offers Create only with CREATE_INSTANCE_INVITE and Delete only with DELETE_INSTANCE_INVITE', () => {
    m.invites.mockReturnValue({ invites: [invite()], query: query() });
    render({ read: true, create: false, remove: false });
    expect(screen.queryByRole('button', { name: 'Create invite' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Delete invite abc123' })).toBeNull();
  });

  it('an empty list says so', () => {
    m.invites.mockReturnValue({ invites: [], query: query() });
    render();
    expect(screen.getByText('No invites yet. Create one to let people join the instance.')).toBeInTheDocument();
  });

  it('a user without READ_INSTANCE_INVITE gets the no-access notice and sends no list request', () => {
    m.invites.mockReturnValue({ invites: [], query: query() });
    render({ read: false, create: false, remove: false });
    expect(m.invites).toHaveBeenLastCalledWith(false);
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
  });
});
