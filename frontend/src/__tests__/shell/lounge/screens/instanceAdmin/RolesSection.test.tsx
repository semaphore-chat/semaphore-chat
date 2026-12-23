/**
 * Instance admin > Roles (shell/lounge/screens/instanceAdmin/RolesSection.tsx): the list and its detail, creating and
 * editing a role's permissions, deleting one, taking a member away, and the permission gates.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen, within } from '@testing-library/react';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { RolesSection } from '../../../../../shell/lounge/screens/instanceAdmin/RolesSection';
import type { AdminRolesRights } from '../../../../../data/instanceAdmin';
import type { RoleDto, RoleUserDto } from '../../../../../api-client/types.gen';

const RIGHTS: AdminRolesRights = { read: true, write: true, readUsers: true, assign: true, actorId: 'u-admin' };

const role = (overrides: Partial<RoleDto> = {}): RoleDto => ({
  id: 'r-mod',
  name: 'Moderator',
  position: 1,
  colour: null,
  hoist: false,
  isDefault: false,
  createdAt: '2026-01-01T00:00:00.000Z',
  actions: ['BAN_USER'],
  ...overrides,
});

const member: RoleUserDto = { userId: 'u-ada', username: 'ada', displayName: 'Ada Lovelace' };

const m = vi.hoisted(() => ({
  create: vi.fn(),
  update: vi.fn(),
  remove: vi.fn(),
  removeMember: vi.fn(),
  roles: vi.fn(),
  members: vi.fn(),
}));

vi.mock('../../../../../data/adminRoles', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../../data/adminRoles')>();
  return {
    ...actual,
    useInstanceRoles: (...args: unknown[]) => m.roles(...args),
    useInstanceRoleEditor: () => ({ create: m.create, update: m.update, remove: m.remove, saving: false }),
    useInstanceRoleMembers: () => m.members(),
    useRemoveInstanceRoleMember: () => ({ remove: m.removeMember, removing: false }),
  };
});

const render = (rights: AdminRolesRights = RIGHTS) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <RolesSection rights={rights} onBack={() => {}} />
    </KitProvider>,
  );

const query = () => ({ isPending: false, isError: false, refetch: vi.fn() });

describe('RolesSection', () => {
  it('lists roles with a permission count and human permission labels', async () => {
    m.roles.mockReturnValue({ roles: [role()], query: query() });
    m.members.mockReturnValue({ members: [member], query: query() });
    const { user } = render();
    expect(screen.getByText('Moderator')).toBeInTheDocument();
    expect(screen.getByText('1 permission')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^Moderator/ }));
    expect(screen.getByText('Ban users')).toBeInTheDocument();
    expect(screen.queryByText('BAN_USER')).toBeNull();
    expect(screen.getByText('Ada Lovelace')).toBeInTheDocument();
  });

  it('creates a role with the permissions ticked', async () => {
    m.create.mockResolvedValue(undefined);
    m.roles.mockReturnValue({ roles: [role()], query: query() });
    m.members.mockReturnValue({ members: [], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Create role' }));
    const dialog = await screen.findByRole('dialog', { name: 'Create instance role' });
    await user.type(within(dialog).getByLabelText('Role name'), 'Support');
    await user.click(within(dialog).getByRole('checkbox', { name: 'Ban users' }));
    await user.click(within(dialog).getByRole('button', { name: 'Create role' }));
    expect(m.create).toHaveBeenCalledWith('Support', ['BAN_USER']);
  });

  it('edits a role and its permissions', async () => {
    m.update.mockResolvedValue(undefined);
    m.roles.mockReturnValue({ roles: [role()], query: query() });
    m.members.mockReturnValue({ members: [], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Edit Moderator' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit Moderator' });
    const name = within(dialog).getByLabelText('Role name');
    await user.clear(name);
    await user.type(name, 'Support');
    await user.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(m.update).toHaveBeenCalledWith(role(), 'Support', ['BAN_USER']);
  });

  it('deletes a role after the question', async () => {
    m.remove.mockResolvedValue(undefined);
    m.roles.mockReturnValue({ roles: [role()], query: query() });
    m.members.mockReturnValue({ members: [], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Delete Moderator' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Moderator?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete role' }));
    expect(m.remove).toHaveBeenCalledWith('r-mod');
  });

  it("shows the server's message when deleting is refused", async () => {
    m.remove.mockRejectedValue({ statusCode: 403, message: 'The default role cannot be deleted.' });
    m.roles.mockReturnValue({ roles: [role()], query: query() });
    m.members.mockReturnValue({ members: [], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Delete Moderator' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Moderator?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete role' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('The default role cannot be deleted.');
  });

  it('takes a member away from a role', async () => {
    m.removeMember.mockResolvedValue(undefined);
    m.roles.mockReturnValue({ roles: [role()], query: query() });
    m.members.mockReturnValue({ members: [member], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: /^Moderator/ }));
    await user.click(screen.getByRole('button', { name: 'Remove Ada Lovelace from Moderator' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove Ada Lovelace from Moderator?' });
    await user.click(within(dialog).getByRole('button', { name: 'Remove role' }));
    expect(m.removeMember).toHaveBeenCalledWith('u-ada');
  });

  it('warns when you remove your own account from a role', async () => {
    m.roles.mockReturnValue({ roles: [role()], query: query() });
    m.members.mockReturnValue({ members: [{ userId: 'u-admin', username: 'admin', displayName: 'Admin' }], query: query() });
    const { user } = render();
    await user.click(screen.getByRole('button', { name: /^Moderator/ }));
    await user.click(screen.getByRole('button', { name: 'Remove Admin from Moderator' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove yourself from Moderator?' });
    expect(dialog).toHaveTextContent("You'll lose this role's access straight away. Only an owner can give it back.");
  });

  it('the default role gets no Delete and no editable name', async () => {
    m.roles.mockReturnValue({ roles: [role({ id: 'r-default', name: 'Instance Admin', isDefault: true })], query: query() });
    m.members.mockReturnValue({ members: [], query: query() });
    const { user } = render();
    expect(screen.getByText('Default')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete Instance Admin' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Edit Instance Admin' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit Instance Admin' });
    expect(within(dialog).getByLabelText('Role name')).toBeDisabled();
  });

  it('shows no editor without UPDATE_INSTANCE_SETTINGS and no members without READ_USER', async () => {
    m.roles.mockReturnValue({ roles: [role()], query: query() });
    m.members.mockReturnValue({ members: [], query: query() });
    const { user } = render({ read: true, write: false, readUsers: false, assign: false, actorId: 'u-admin' });
    expect(screen.queryByRole('button', { name: 'Create role' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Edit Moderator' })).toBeNull();
    await user.click(screen.getByRole('button', { name: /^Moderator/ }));
    expect(screen.getByText("You can't see who has this role.")).toBeInTheDocument();
  });

  it('a user without READ_INSTANCE_SETTINGS gets the no-access notice and no list request', () => {
    m.roles.mockReturnValue({ roles: [], query: query() });
    m.members.mockReturnValue({ members: [], query: query() });
    render({ read: false, write: false, readUsers: false, assign: false, actorId: null });
    expect(m.roles).toHaveBeenLastCalledWith(false);
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
  });
});
