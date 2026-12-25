/**
 * Instance admin > Users (shell/lounge/screens/instanceAdmin/UsersSection.tsx): the list, each action's call and its
 * error, the password and instance-role dialogs, and the permission gates.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { copyToClipboard } from '../../../../../utils/clipboard';
import { UsersSection } from '../../../../../shell/lounge/screens/instanceAdmin/UsersSection';
import type { AdminUsersRights } from '../../../../../data/instanceAdmin';
import type { AdminUserEntity, RoleDto } from '../../../../../api-client/types.gen';

const RIGHTS: AdminUsersRights = {
  read: true,
  update: true,
  ban: true,
  remove: true,
  roles: true,
  actorIsOwner: true,
  actorId: 'u-admin',
};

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
  hasPassword: true,
  linked: false,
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
  colour: null,
  hoist: false,
};

const m = vi.hoisted(() => ({
  ban: vi.fn(),
  unban: vi.fn(),
  promote: vi.fn(),
  demote: vi.fn(),
  remove: vi.fn(),
  setPassword: vi.fn(),
  removeLink: vi.fn(),
  publicSettings: vi.fn(),
  resetPassword: vi.fn(),
  assign: vi.fn(),
  removeRole: vi.fn(),
  roleUserIds: new Set<string>(),
  users: vi.fn(),
}));

vi.mock('../../../../../data/auth', () => ({ usePublicSettings: () => m.publicSettings() }));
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
    removeProviderLink: m.removeLink,
    resetPassword: m.resetPassword,
    saving: false,
  }),
  useAdminUserRoleAssignment: () => ({ assign: m.assign, remove: m.removeRole, saving: false }),
}));

vi.mock('../../../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../../../../utils/clipboard', () => ({ copyToClipboard: vi.fn().mockResolvedValue(undefined) }));

const render = (rights: AdminUsersRights = RIGHTS, path = '/admin/users') =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <UsersSection rights={rights} onBack={() => {}} />
    </KitProvider>,
    { routerProps: { initialEntries: [path] } },
  );

beforeEach(() => {
  vi.clearAllMocks();
  m.roleUserIds.clear();
  m.publicSettings.mockReturnValue({ passwordSignIn: true, oidc: null });
});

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

  it('takes a role away again after the question', async () => {
    m.removeRole.mockResolvedValue(undefined);
    m.roleUserIds.add('u-ada');
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Instance roles' }));
    const dialog = await screen.findByRole('dialog', { name: 'Instance roles for Ada Lovelace' });
    await actor.click(within(dialog).getByRole('switch', { name: /Moderator/ }));
    const confirm = await screen.findByRole('dialog', { name: 'Remove Moderator from Ada Lovelace?' });
    expect(m.removeRole).not.toHaveBeenCalled();
    await actor.click(within(confirm).getByRole('button', { name: 'Remove role' }));
    expect(m.removeRole).toHaveBeenCalledWith('u-ada', 'r-mod');
    m.roleUserIds.clear();
  });

  it('warns before taking your own role away', async () => {
    m.roleUserIds.add('u-ada');
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render({ ...RIGHTS, actorId: 'u-ada' });
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Instance roles' }));
    const dialog = await screen.findByRole('dialog', { name: 'Instance roles for Ada Lovelace' });
    await actor.click(within(dialog).getByRole('switch', { name: /Moderator/ }));
    const confirm = await screen.findByRole('dialog', { name: 'Remove Moderator from yourself?' });
    expect(confirm).toHaveTextContent("You'll lose this role's access straight away. Only an owner can give it back.");
    m.roleUserIds.clear();
  });

  it('hides every action without its permission', async () => {
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render({ read: true, update: false, ban: false, remove: false, roles: false, actorIsOwner: false, actorId: 'u-admin' });
    expect(screen.queryByRole('button', { name: 'Actions for Ada Lovelace' })).toBeNull();
  });

  it('offers exactly the actions each permission alone allows', async () => {
    const cases: { rights: Partial<AdminUsersRights>; expected: string[] }[] = [
      { rights: { ban: true }, expected: ['Ban user'] },
      { rights: { update: true }, expected: ['Reset password'] },
      { rights: { remove: true }, expected: ['Delete user'] },
      { rights: { roles: true }, expected: ['Instance roles'] },
      { rights: { update: true, remove: true }, expected: ['Reset password', 'Delete user'] },
    ];
    for (const entry of cases) {
      m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
      const { user: actor, unmount } = render({
        read: true,
        update: false,
        ban: false,
        remove: false,
        roles: false,
        actorIsOwner: false,
        actorId: 'u-admin',
        ...entry.rights,
      });
      await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
      const menu = await screen.findByRole('menu', { name: 'Actions for Ada Lovelace' });
      expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent)).toEqual(entry.expected);
      unmount();
    }
  });

  it('offers owner-only actions only to an owner', async () => {
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render({ ...RIGHTS, actorIsOwner: false });
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    const menu = await screen.findByRole('menu', { name: 'Actions for Ada Lovelace' });
    expect(within(menu).queryByRole('menuitem', { name: 'Make owner' })).toBeNull();
    expect(within(menu).getByRole('menuitem', { name: 'Reset password' })).toBeInTheDocument();
  });

  it("hides an owner's password reset from a non-owner admin", async () => {
    m.users.mockReturnValue({
      users: [user({ id: 'u-owner', username: 'owner', displayName: 'Owner', role: 'OWNER' })],
      query: { isPending: false, isError: false, refetch: vi.fn() },
    });
    render({ ...RIGHTS, actorIsOwner: false, roles: false });
    expect(screen.queryByRole('button', { name: 'Actions for Owner' })).toBeNull();
  });

  it('hides ban and delete on your own account', async () => {
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render({ ...RIGHTS, actorId: 'u-ada' });
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    const menu = await screen.findByRole('menu', { name: 'Actions for Ada Lovelace' });
    expect(within(menu).queryByRole('menuitem', { name: 'Ban user' })).toBeNull();
    expect(within(menu).queryByRole('menuitem', { name: 'Delete user' })).toBeNull();
  });

  it('starts the status filter from the URL', () => {
    m.users.mockReturnValue({ users: [user({ banned: true })], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render(RIGHTS, '/admin/users?status=banned');
    expect(m.users).toHaveBeenLastCalledWith(
      { search: '', status: 'banned', role: 'all' },
      true,
    );
    expect(screen.getByRole('combobox', { name: 'Status' })).toHaveTextContent('Banned');
  });

  it('does not fetch the list without READ_USER', () => {
    m.users.mockReturnValue({ users: [], query: { isPending: false, isError: false, refetch: vi.fn() } });
    render({ read: false, update: false, ban: false, remove: false, roles: false, actorIsOwner: false, actorId: null });
    expect(m.users).toHaveBeenLastCalledWith(expect.anything(), false);
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
  });

  it('generates a revealed password with a copy button', async () => {
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ada Lovelace' });
    await actor.click(within(dialog).getByRole('button', { name: 'Generate a password' }));
    const field = within(dialog).getByLabelText('New password');
    expect(field).toHaveAttribute('type', 'text');
    const generated = (field as HTMLInputElement).value;
    expect(generated.length).toBe(16);
    expect(within(dialog).getByLabelText('Confirm password')).toHaveValue(generated);
    await actor.click(within(dialog).getByRole('button', { name: 'Copy password' }));
    expect(copyToClipboard).toHaveBeenCalledWith(generated);
  });

  it('keeps the password on screen after it is set, then clears everything on close', async () => {
    m.setPassword.mockResolvedValue(undefined);
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ada Lovelace' });
    await actor.type(within(dialog).getByLabelText('New password'), 'supersecret');
    await actor.type(within(dialog).getByLabelText('Confirm password'), 'supersecret');
    await actor.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    expect(await within(dialog).findByText('Password updated. The user can sign in with it now.')).toBeInTheDocument();
    expect(within(dialog).getByText('supersecret')).toBeInTheDocument();
    await actor.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(m.resetPassword).toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Reset password' }));
    const reopened = await screen.findByRole('dialog', { name: 'Reset password for Ada Lovelace' });
    expect(within(reopened).getByLabelText('New password')).toHaveValue('');
    expect(within(reopened).getByLabelText('Confirm password')).toHaveValue('');
  });

  it('clears the typed password fields on Cancel', async () => {
    m.users.mockReturnValue({ users: [user()], query: { isPending: false, isError: false, refetch: vi.fn() } });
    const { user: actor } = render();
    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ada Lovelace' });
    await actor.type(within(dialog).getByLabelText('New password'), 'supersecret');
    await actor.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(m.resetPassword).toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await actor.click(screen.getByRole('button', { name: 'Actions for Ada Lovelace' }));
    await actor.click(await screen.findByRole('menuitem', { name: 'Reset password' }));
    const reopened = await screen.findByRole('dialog', { name: 'Reset password for Ada Lovelace' });
    expect(within(reopened).getByLabelText('New password')).toHaveValue('');
  });

  describe('accounts that sign in with a provider', () => {
    const show = (...accounts: AdminUserEntity[]) =>
      m.users.mockReturnValue({ users: accounts, query: { isPending: false, isError: false, refetch: vi.fn() } });
    const openMenu = async (actor: ReturnType<typeof render>['user'], name = 'Ada Lovelace') => {
      await actor.click(screen.getByRole('button', { name: `Actions for ${name}` }));
    };
    const askToRemove = async (actor: ReturnType<typeof render>['user'], name = 'Ada Lovelace') => {
      await openMenu(actor, name);
      await actor.click(await screen.findByRole('menuitem', { name: 'Remove provider link' }));
      return screen.findByRole('dialog', { name: `Remove ${name}'s provider link?` });
    };

    it('marks them, and leaves a plain account unmarked', () => {
      show(user({ linked: true, hasPassword: false }), user({ id: 'u-bo', username: 'bo', displayName: 'Bo' }));
      render();
      expect(screen.getByText('@ada · Linked to the provider · No password')).toBeInTheDocument();
      expect(screen.getByText('@bo')).toBeInTheDocument();
    });

    it('keeps a phone row short: the sign-in notes, and only an unusual role or status', () => {
      const original = window.matchMedia;
      // A 390 px screen, for the kit's width queries
      window.matchMedia = ((query: string) => {
        const min = /min-width:\s*([\d.]+)px/.exec(query);
        const max = /max-width:\s*([\d.]+)px/.exec(query);
        const matches = query.startsWith('not all')
          ? 390 < Number(min?.[1])
          : !/pointer|hover|prefers-/.test(query) &&
            Boolean(min || max) &&
            (!min || 390 >= Number(min[1])) &&
            (!max || 390 <= Number(max[1])) &&
            !query.includes('not (');
        return { matches, media: query, addEventListener: () => {}, removeEventListener: () => {}, addListener: () => {}, removeListener: () => {} };
      }) as unknown as typeof window.matchMedia;
      try {
        show(
          user({ linked: true, hasPassword: false }),
          user({ id: 'u-bo', username: 'bo', displayName: 'Bo', banned: true }),
          user({ id: 'u-cy', username: 'cy', displayName: 'Cy', role: 'OWNER' }),
        );
        render();
        expect(screen.getByText('@ada · Linked to the provider · No password')).toBeInTheDocument();
        expect(screen.getByText(/^@bo · Joined /)).toBeInTheDocument();
        expect(screen.queryByText('Active')).toBeNull();
        expect(screen.queryByText('User')).toBeNull();
        const list = within(screen.getByRole('list', { name: 'Users' }));
        expect(list.getByText('Banned')).toBeInTheDocument();
        expect(list.getByText('Owner')).toBeInTheDocument();
      } finally {
        window.matchMedia = original;
      }
    });

    it('removes a link after saying it signs them out', async () => {
      m.removeLink.mockResolvedValue(undefined);
      show(user({ linked: true }));
      const { user: actor } = render();
      const dialog = await askToRemove(actor);
      expect(within(dialog).getByText('This signs them out everywhere.')).toBeInTheDocument();
      await actor.click(within(dialog).getByRole('button', { name: 'Remove link' }));
      expect(m.removeLink).toHaveBeenCalledWith('u-ada');
    });

    it('says they are locked out while passwords are off', async () => {
      m.publicSettings.mockReturnValue({ passwordSignIn: false, oidc: {} });
      show(user({ linked: true }));
      const { user: actor } = render();
      const dialog = await askToRemove(actor);
      expect(within(dialog).getByText(/can't sign in until they're linked again or passwords are turned back on/)).toBeInTheDocument();
    });

    it('says an account without a password needs one to connect again while passwords are off', async () => {
      m.publicSettings.mockReturnValue({ passwordSignIn: false, oidc: {} });
      show(user({ linked: true, hasPassword: false }));
      const { user: actor } = render();
      const dialog = await askToRemove(actor);
      expect(within(dialog).getByText(/can't connect again until you set one with Reset password/)).toBeInTheDocument();
      expect(within(dialog).queryByText(/passwords are turned back on/)).toBeNull();
    });

    it('says what a new password is for while passwords are off', async () => {
      m.publicSettings.mockReturnValue({ passwordSignIn: false, oidc: {} });
      m.setPassword.mockResolvedValue(undefined);
      show(user({ linked: true }));
      const { user: actor } = render();
      await openMenu(actor);
      await actor.click(await screen.findByRole('menuitem', { name: 'Reset password' }));
      const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ada Lovelace' });
      await actor.type(within(dialog).getByLabelText('New password'), 'supersecret');
      await actor.type(within(dialog).getByLabelText('Confirm password'), 'supersecret');
      await actor.click(within(dialog).getByRole('button', { name: 'Reset password' }));
      expect(await within(dialog).findByText(/they can only use it to connect their account/)).toBeInTheDocument();
    });

    it('says an account without a password needs one set', async () => {
      show(user({ linked: true, hasPassword: false }));
      const { user: actor } = render();
      const dialog = await askToRemove(actor);
      expect(within(dialog).getByText(/until you set one with Reset password/)).toBeInTheDocument();
    });

    it.each<[string, Partial<AdminUserEntity>, Partial<AdminUsersRights>, boolean]>([
      ['an account with no link', { linked: false }, {}, true],
      ['an owner’s, to someone who is not an owner', { linked: true, role: 'OWNER' }, { actorIsOwner: false }, true],
      ['one’s own as an owner while passwords are off', { linked: true, role: 'OWNER', id: 'u-admin' }, {}, false],
    ])('offers no removal for %s', async (_name, overrides, rights, passwords) => {
      m.publicSettings.mockReturnValue({ passwordSignIn: passwords, oidc: null });
      show(user(overrides));
      const { user: actor } = render({ ...RIGHTS, ...rights });
      const button = screen.queryByRole('button', { name: 'Actions for Ada Lovelace' });
      if (button) await actor.click(button);
      expect(screen.queryByRole('menuitem', { name: 'Remove provider link' })).toBeNull();
    });

    it('warns, when deleting with a provider on, that auto register can bring them back', async () => {
      m.publicSettings.mockReturnValue({ passwordSignIn: true, oidc: {} });
      show(user());
      const { user: actor } = render();
      await openMenu(actor);
      await actor.click(await screen.findByRole('menuitem', { name: 'Delete user' }));
      const dialog = await screen.findByRole('dialog', { name: 'Delete Ada Lovelace?' });
      expect(within(dialog).getByText(/Ban them instead/)).toBeInTheDocument();
    });
  });

});
