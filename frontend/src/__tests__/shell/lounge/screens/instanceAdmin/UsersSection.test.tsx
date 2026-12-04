/**
 * Instance admin > Users (shell/lounge/screens/instanceAdmin/UsersSection.tsx): the list, each action's call and its
 * error, the password and instance-role dialogs, and the permission gates.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, within } from '@testing-library/react';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { UsersSection } from '../../../../../shell/lounge/screens/instanceAdmin/UsersSection';
import type { AdminUsersRights } from '../../../../../data/instanceAdmin';
import type { AdminUserEntity, RoleDto } from '../../../../../api-client/types.gen';

const RIGHTS: AdminUsersRights = { read: true, update: true, ban: true, remove: true, roles: true };

const user = (overrides: Partial<AdminUserEntity> = {}): AdminUserEntity => ({
  id: 'u-ada',
  username: 'ada',
  displayName: 'Ada Lovelace',
  email: null,
  verified: true,
  createdAt: '2026-01-01T00:00:00.000Z',
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: null,
  bio: null,
  status: null,
  statusUpdatedAt: null,
  banned: false,
  bannedAt: null,
  bannedById: null,
  storageQuotaBytes: 1024,
  storageUsedBytes: 0,
  role: 'USER',
  ...overrides,
});

const ROLE: RoleDto = {
  id: 'r-mod',
  name: 'Moderator',
  position: 1,
  isDefault: false,
  createdAt: '2026-01-01T00:00:00.000Z',
  actions: ['BAN_USER'],
};

const m = vi.hoisted(() => ({
  ban: vi.fn(),
  unban: vi.fn(),
  promote: vi.fn(),
  demote: vi.fn(),
  remove: vi.fn(),
  setPassword: vi.fn(),
  assign: vi.fn(),
  removeRole: vi.fn(),
  roleUserIds: new Set<string>(),
  users: vi.fn(),
}));

vi.mock('../../../../../data/adminUsers', () => ({
  adminUserName: (entry: AdminUserEntity) => entry.displayName || entry.username,
  instanceRoleLabel: (role: string) => (role === 'OWNER' ? 'Owner' : 'User'),
  useAdminUsers: (...args: unknown[]) => m.users(...args),
  useInstanceRoleChoices: () => ({ roles: [ROLE], query: { isPending: false, isError: false, refetch: vi.fn() } }),
  useInstanceRoleUsers: () => ({ userIds: m.roleUserIds, query: { isPending: false, isError: false, refetch: vi.fn() } }),
  useAdminUserActions: () => ({
    ban: m.ban,
    unban: m.unban,
    promote: m.promote,
    demote: m.demote,
    remove: m.remove,
    setPassword: m.setPassword,
    saving: false,
  }),
  useAdminUserRoleAssignment: () => ({ assign: m.assign, remove: m.removeRole, saving: false }),
}));

vi.mock('../../../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));

const render = (rights: AdminUsersRights = RIGHTS) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <UsersSection rights={rights} onBack={() => {}} />
    </KitProvider>,
  );

describe('UsersSection', () => {
  it('lists accounts with plain role and status labels', () => {
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render();
    expect(screen.getByText('Ada Lovelace')).toBeInTheDocument();
    expect(screen.getByText('@ada')).toBeInTheDocument();
    expect(screen.getAllByText('User').length).toBeGreaterThan(0);
    expect(screen.getByText('Active')).toBeInTheDocument();
    expect(screen.queryByText('USER')).toBeNull();
  });

  it('bans an account after the question', async () => {
    m.ban.mockResolvedValue(undefined);
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Ban user' }));
    const dialog = await screen.findByRole('dialog', { name: 'Ban Ada Lovelace?' });
    await actor.click(within(dialog).getByRole('button', { name: 'Ban user' }));
    expect(m.ban).toHaveBeenCalledWith('u-ada');
  });

  it("shows the server's message when an action is refused", async () => {
    m.ban.mockRejectedValue({ statusCode: 403, message: 'Only the owner may ban another owner.' });
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Ban user' }));
    const dialog = await screen.findByRole('dialog', { name: 'Ban Ada Lovelace?' });
    await actor.click(within(dialog).getByRole('button', { name: 'Ban user' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Only the owner may ban another owner.');
  });

  it('resets a password through the dialog', async () => {
    m.setPassword.mockResolvedValue(undefined);
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ada Lovelace' });
    await actor.type(within(dialog).getByLabelText('New password'), 'supersecret');
    await actor.type(within(dialog).getByLabelText('Confirm password'), 'supersecret');
    await actor.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    expect(m.setPassword).toHaveBeenCalledWith('u-ada', 'supersecret');
  });

  it('assigns an instance role from the roles dialog', async () => {
    m.assign.mockResolvedValue(undefined);
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Instance roles' }));
    const dialog = await screen.findByRole('dialog', { name: 'Instance roles for Ada Lovelace' });
    await actor.click(within(dialog).getByRole('switch', { name: /Moderator/ }));
    expect(m.assign).toHaveBeenCalledWith('u-ada', 'r-mod');
  });

  it('unbans a banned account', async () => {
    m.unban.mockResolvedValue(undefined);
    m.users.mockReturnValue({ users: [user({ banned: true })], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Unban user' }));
    const dialog = await screen.findByRole('dialog', { name: 'Unban Ada Lovelace?' });
    await actor.click(within(dialog).getByRole('button', { name: 'Unban user' }));
    expect(m.unban).toHaveBeenCalledWith('u-ada');
  });

  it('promotes an account', async () => {
    m.promote.mockResolvedValue(undefined);
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Make owner' }));
    const dialog = await screen.findByRole('dialog', { name: 'Make Ada Lovelace an owner?' });
    await actor.click(within(dialog).getByRole('button', { name: 'Make owner' }));
    expect(m.promote).toHaveBeenCalledWith('u-ada');
  });

  it('demotes an owner', async () => {
    m.demote.mockResolvedValue(undefined);
    m.users.mockReturnValue({
      users: [user({ role: 'OWNER' })],
      query: { isPending: false, isError: false, refetch: vi.fn() },
    });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Make user' }));
    const dialog = await screen.findByRole('dialog', { name: 'Make Ada Lovelace a regular user?' });
    await actor.click(within(dialog).getByRole('button', { name: 'Make user' }));
    expect(m.demote).toHaveBeenCalledWith('u-ada');
  });

  it('deletes an account after the warning', async () => {
    m.remove.mockResolvedValue(undefined);
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Delete user' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Ada Lovelace?' });
    await actor.click(within(dialog).getByRole('button', { name: 'Delete user' }));
    expect(m.remove).toHaveBeenCalledWith('u-ada');
  });

  it('takes a role away again', async () => {
    m.removeRole.mockResolvedValue(undefined);
    m.roleUserIds.add('u-ada');
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Instance roles' }));
    const dialog = await screen.findByRole('dialog', { name: 'Instance roles for Ada Lovelace' });
    await actor.click(within(dialog).getByRole('switch', { name: /Moderator/ }));
    expect(m.removeRole).toHaveBeenCalledWith('u-ada', 'r-mod');
    m.roleUserIds.clear();
  });

  it('hides every action without its permission', async () => {
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render({ read: true, update: false, ban: false, remove: false, roles: false });
    expect(screen.queryByRole('button', { name: 'Actions for Ada Lovelace' })).toBeNull();
  });

  it('a user without READ_USER gets the no-access notice', () => {
    m.users.mockReturnValue({ users: [], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render({ read: false, update: false, ban: false, remove: false, roles: false });
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
  });
});
