/**
 * Instance admin > Users (#848 C4): every account, filtered by name, status and instance role, with the
 * actions on each one: ban and unban, promote and demote, the instance roles dialog, a password reset and deletion.
 * Each action is offered only when the user holds its permission; every destructive one asks first.
 */
import { useEffect, useState, type JSX } from 'react';
import { useSearchParams } from 'react-router-dom';
import {
  Alert,
  Avatar,
  Button,
  Dialog,
  Icon,
  IconButton,
  ListRow,
  Menu,
  PasswordField,
  Pill,
  SelectField,
  Stack,
  Switch,
  Table,
  Text,
  TextField,
  personColour,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
  type MenuEntry,
  type TableRow,
} from '../../../../kit';
import type { AdminUserEntity } from '../../../../api-client/types.gen';
import {
  adminUserName,
  instanceRoleLabel,
  useAdminUserActions,
  useAdminUserRoleAssignment,
  useAdminUsers,
  useInstanceRoleChoices,
  useInstanceRoleUsers,
  type AdminUserFilters,
} from '../../../../data/adminUsers';
import type { AdminUsersRights } from '../../../../data/instanceAdmin';
import { usePublicSettings } from '../../../../data/auth';
import { permissionCount } from '../../../../data/adminRoles';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { copyToClipboard } from '../../../../utils/clipboard';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { AdminHeading, EmptyLine, FilterRow, LoadError, LoadingRows, NoAccess } from './parts';

const STATUS_OPTIONS = [
  { value: 'all', label: 'All' },
  { value: 'active', label: 'Active' },
  { value: 'banned', label: 'Banned' },
];

const ROLE_OPTIONS = [
  { value: 'all', label: 'All' },
  { value: 'OWNER', label: 'Owner' },
  { value: 'USER', label: 'User' },
];

const dateLabel = (value: string | null): string => (value === null ? 'Never' : new Date(value).toLocaleDateString());

type UserAction = 'ban' | 'unban' | 'promote' | 'demote' | 'delete' | 'unlink';

const ACTION_TEXT: Record<UserAction, { title(name: string): string; description: string; label: string; done(name: string): string }> = {
  ban: {
    title: (name) => `Ban ${name}?`,
    description: "They can't sign in until someone unbans them.",
    label: 'Ban user',
    done: (name) => `Banned ${name}`,
  },
  unban: {
    title: (name) => `Unban ${name}?`,
    description: 'They can sign in and use the instance again.',
    label: 'Unban user',
    done: (name) => `Unbanned ${name}`,
  },
  promote: {
    title: (name) => `Make ${name} an owner?`,
    description: 'An owner has every instance permission, including this page.',
    label: 'Make owner',
    done: (name) => `Made ${name} an owner`,
  },
  demote: {
    title: (name) => `Make ${name} a regular user?`,
    description: 'They lose every instance permission except what their roles grant.',
    label: 'Make user',
    done: (name) => `Made ${name} a regular user`,
  },
  delete: {
    title: (name) => `Delete ${name}?`,
    description: 'Their account and its messages are removed for good. This cannot be undone.',
    label: 'Delete user',
    done: (name) => `Deleted ${name}`,
  },
  unlink: {
    title: (name) => `Remove ${name}'s provider link?`,
    description: 'This signs them out everywhere.',
    label: 'Remove link',
    done: (name) => `Removed ${name}'s provider link`,
  },
};

/** What an action takes with it, given how this server signs people in. */
function actionDescription(
  kind: UserAction,
  user: AdminUserEntity,
  signIn: { provider: boolean; passwords: boolean },
): string {
  const { description } = ACTION_TEXT[kind];
  if (kind === 'unlink') {
    if (!user.hasPassword) {
      // Connecting again takes the account's password, so passwords being off changes what it is for.
      return signIn.passwords
        ? `${description} They have no password, so they can't sign in until you set one with Reset password.`
        : `${description} They have no password, so they can't connect again until you set one with Reset password.`;
    }
    return signIn.passwords
      ? description
      : `${description} Password sign-in is off, so they can't sign in until they're linked again or passwords are turned back on.`;
  }
  if (kind === 'delete' && signIn.provider) {
    return `${description} If new accounts are made automatically, they can sign in with the provider again and get a new, empty account. Ban them instead to keep them out.`;
  }
  return description;
}

/** "Linked to the provider", "No password": how the account signs in, when it is not just by password. */
const signInNotes = (user: AdminUserEntity): string[] => [
  ...(user.linked ? ['Linked to the provider'] : []),
  ...(user.hasPassword ? [] : ['No password']),
];

function UserAvatar({ user }: { user: AdminUserEntity }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(user.avatarUrl);
  return (
    <Avatar
      decorative
      name={adminUserName(user)}
      src={blobUrl ?? undefined}
      colour={personColour(user.id)}
      size="sm"
    />
  );
}

function UserStatus({ user }: { user: AdminUserEntity }): JSX.Element {
  return user.banned ? (
    <Pill size="sm" tone="danger">
      Banned
    </Pill>
  ) : (
    <Pill size="sm" tone="positive">
      Active
    </Pill>
  );
}

function UserRolePill({ user }: { user: AdminUserEntity }): JSX.Element {
  return (
    <Pill size="sm" tone={user.role === 'OWNER' ? 'accent' : 'neutral'}>
      {instanceRoleLabel(user.role)}
    </Pill>
  );
}

const isSelf = (user: AdminUserEntity, rights: AdminUsersRights): boolean =>
  rights.actorId !== null && user.id === rights.actorId;

/** An owner's password is the owner's to reset (`user.service.ts:694-704`). */
const canResetPassword = (user: AdminUserEntity, rights: AdminUsersRights): boolean =>
  rights.update && (user.role !== 'OWNER' || rights.actorIsOwner);

/** Whether the menu has anything for this account, by the server's own rules. */
function hasUserActions(user: AdminUserEntity, rights: AdminUsersRights): boolean {
  const self = isSelf(user, rights);
  return (
    (rights.ban && user.role !== 'OWNER' && !self) ||
    (rights.update && rights.actorIsOwner) ||
    rights.roles ||
    canResetPassword(user, rights) ||
    (rights.remove && user.role !== 'OWNER' && !self)
  );
}

export function UsersSection({ rights, onBack }: { rights: AdminUsersRights; onBack: () => void }): JSX.Element {
  const [searchParams] = useSearchParams();
  const [search, setSearch] = useState('');
  // `?status=banned|active` (the dashboard's "Banned users" tile) starts the filter there.
  const [status, setStatus] = useState<AdminUserFilters['status']>(() => {
    const initial = searchParams.get('status');
    return initial === 'banned' || initial === 'active' ? initial : 'all';
  });
  const [role, setRole] = useState<AdminUserFilters['role']>('all');
  const [menuUser, setMenuUser] = useState<AdminUserEntity | null>(null);
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const [action, setAction] = useState<{ kind: UserAction; user: AdminUserEntity } | null>(null);
  const [rolesUser, setRolesUser] = useState<AdminUserEntity | null>(null);
  const [passwordUser, setPasswordUser] = useState<AdminUserEntity | null>(null);
  const { users, query } = useAdminUsers({ search, status, role }, rights.read);
  const actions = useAdminUserActions();
  const publicSettings = usePublicSettings();
  const signIn = {
    provider: Boolean(publicSettings?.oidc),
    passwords: publicSettings?.passwordSignIn !== false,
  };
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const asRows = useWidthRange() !== 'wide';

  const confirm = useConfirmDestructive({
    title: action ? ACTION_TEXT[action.kind].title(adminUserName(action.user)) : 'Confirm this action?',
    description: action ? actionDescription(action.kind, action.user, signIn) : '',
    confirmLabel: action ? ACTION_TEXT[action.kind].label : 'Confirm',
    run: async () => {
      if (action === null) return;
      const { kind, user } = action;
      if (kind === 'ban') await actions.ban(user.id);
      else if (kind === 'unban') await actions.unban(user.id);
      else if (kind === 'promote') await actions.promote(user.id);
      else if (kind === 'demote') await actions.demote(user.id);
      else if (kind === 'unlink') await actions.removeProviderLink(user.id);
      else await actions.remove(user.id);
    },
    errorMessage: (error) => {
      logger.error('Failed to change an account:', error);
      return getErrorMessage(error, "Couldn't finish that. Try again.");
    },
    onDone: () => {
      if (action !== null) {
        toasts.show({ id: 'admin-user-action', tone: 'positive', message: ACTION_TEXT[action.kind].done(adminUserName(action.user)) });
      }
      setAction(null);
    },
  });

  const ask = (kind: UserAction, user: AdminUserEntity) => {
    setMenuUser(null);
    setAction({ kind, user });
    confirm.request();
  };

  const menuItems: MenuEntry[] = [];
  if (menuUser !== null) {
    const user = menuUser;
    const self = isSelf(user, rights);
    if (!user.banned && user.role !== 'OWNER' && rights.ban && !self) {
      menuItems.push({ id: 'ban', label: 'Ban user', icon: 'Lock', tone: 'danger', onSelect: () => ask('ban', user) });
    }
    if (user.banned && rights.ban && !self) {
      menuItems.push({ id: 'unban', label: 'Unban user', icon: 'CircleCheck', onSelect: () => ask('unban', user) });
    }
    if (user.role === 'USER' && rights.update && rights.actorIsOwner) {
      menuItems.push({ id: 'promote', label: 'Make owner', icon: 'Crown', onSelect: () => ask('promote', user) });
    }
    if (user.role === 'OWNER' && rights.update && rights.actorIsOwner) {
      menuItems.push({ id: 'demote', label: 'Make user', icon: 'User', onSelect: () => ask('demote', user) });
    }
    if (rights.roles) {
      menuItems.push({ id: 'roles', label: 'Instance roles', icon: 'Shield', onSelect: () => setRolesUser(user) });
    }
    if (canResetPassword(user, rights)) {
      menuItems.push({ id: 'password', label: 'Reset password', icon: 'Lock', onSelect: () => setPasswordUser(user) });
    }
    // The server refuses an owner removing their own link while passwords are off.
    if (user.linked && canResetPassword(user, rights) && !(self && user.role === 'OWNER' && !signIn.passwords)) {
      menuItems.push({ id: 'unlink', label: 'Remove provider link', icon: 'LogOut', tone: 'danger', onSelect: () => ask('unlink', user) });
    }
    if (user.role !== 'OWNER' && rights.remove && !self) {
      menuItems.push({ id: 'delete', label: 'Delete user', icon: 'Trash2', tone: 'danger', onSelect: () => ask('delete', user) });
    }
  }

  if (!rights.read) return <NoAccess title="Users" onBack={onBack} />;

  const openMenu = (user: AdminUserEntity, button: HTMLButtonElement | null) => {
    if (menuUser?.id === user.id && anchor !== null) {
      setMenuUser(null);
      setAnchor(null);
      return;
    }
    setMenuUser(user);
    setAnchor(button);
  };

  // A phone's row has room for the unusual only: an owner, a ban.
  const rowTrailing = (user: AdminUserEntity) => (
    <>
      {(!phone || user.role === 'OWNER') && <UserRolePill user={user} />}
      {(!phone || user.banned) && <UserStatus user={user} />}
      {hasUserActions(user, rights) && (
        <IconButton
          icon="Ellipsis"
          label={`Actions for ${adminUserName(user)}`}
          size={phone ? 'md' : 'sm'}
          aria-haspopup="menu"
          aria-expanded={menuUser?.id === user.id}
          onClick={(event) => openMenu(user, event.currentTarget)}
        />
      )}
    </>
  );

  let body: JSX.Element;
  if (query.isPending) {
    body = <LoadingRows label="Loading users" rows={5} />;
  } else if (query.isError && users.length === 0) {
    body = <LoadError title="Users" onRetry={() => void query.refetch()} />;
  } else if (users.length === 0) {
    body = <EmptyLine>{search.trim() === '' ? 'No accounts match these filters.' : `No one called “${search.trim()}” matches these filters.`}</EmptyLine>;
  } else if (asRows) {
    body = (
      <div role="list" aria-label="Users">
        {users.map((user) => (
          <div role="listitem" key={user.id}>
            <ListRow
              size="lg"
              primary={adminUserName(user)}
              secondary={[
                `@${user.username}`,
                ...signInNotes(user),
                // On a phone, how someone signs in takes the dates' place.
                ...(phone && signInNotes(user).length > 0
                  ? []
                  : [`Joined ${dateLabel(user.createdAt)}`, `Last seen ${dateLabel(user.lastSeen)}`]),
              ].join(' · ')}
              wrap={signInNotes(user).length > 0}
              leading={<UserAvatar user={user} />}
              trailing={rowTrailing(user)}
            />
          </div>
        ))}
      </div>
    );
  } else {
    const rows: TableRow[] = users.map((user) => ({
      id: user.id,
      cells: {
        user: (
          <Stack gap="sm" direction="row">
            <UserAvatar user={user} />
            <Stack gap="xs">
              <Text variant="name">{adminUserName(user)}</Text>
              <Text variant="small" tone="secondary">
                {[`@${user.username}`, ...signInNotes(user)].join(' · ')}
              </Text>
            </Stack>
          </Stack>
        ),
        role: <UserRolePill user={user} />,
        status: <UserStatus user={user} />,
        created: dateLabel(user.createdAt),
        lastSeen: dateLabel(user.lastSeen),
        actions: (
          hasUserActions(user, rights) ? (
            <IconButton
              icon="Ellipsis"
              label={`Actions for ${adminUserName(user)}`}
              size="sm"
              aria-haspopup="menu"
              aria-expanded={menuUser?.id === user.id}
              onClick={(event) => openMenu(user, event.currentTarget)}
            />
          ) : (
            <Text tone="dim">—</Text>
          )
        ),
      },
    }));
    body = (
      <Table
        label="Users"
        columns={[
          { id: 'user', header: 'User' },
          { id: 'role', header: 'Role' },
          { id: 'status', header: 'Status' },
          { id: 'created', header: 'Joined' },
          { id: 'lastSeen', header: 'Last seen' },
          { id: 'actions', header: 'Actions', align: 'end' },
        ]}
        rows={rows}
      />
    );
  }

  return (
    <Stack gap="lg">
      <AdminHeading title="Users" description="Every account on the instance." />
      <FilterRow>
        <TextField
          label="Search users"
          labelHidden
          type="search"
          startIcon="Search"
          placeholder="Search users"
          value={search}
          onChange={setSearch}
        />
        <SelectField label="Status" value={status} onChange={(value) => setStatus(value as AdminUserFilters['status'])} options={STATUS_OPTIONS} />
        <SelectField label="Role" value={role} onChange={(value) => setRole(value as AdminUserFilters['role'])} options={ROLE_OPTIONS} />
      </FilterRow>
      {body}
      <Menu
        open={menuUser !== null}
        anchor={anchor}
        onClose={() => {
          setMenuUser(null);
          setAnchor(null);
        }}
        label={menuUser ? `Actions for ${adminUserName(menuUser)}` : 'Account actions'}
        placement="bottom-end"
        items={menuItems}
      />
      {confirm.dialog}
      <InstanceRolesDialog user={rolesUser} rights={rights} onClose={() => setRolesUser(null)} />
      <ResetPasswordDialog user={passwordUser} passwords={signIn.passwords} onClose={() => setPasswordUser(null)} />
    </Stack>
  );
}

function InstanceRolesDialog({
  user,
  rights,
  onClose,
}: {
  user: AdminUserEntity | null;
  rights: AdminUsersRights;
  onClose(): void;
}): JSX.Element {
  const open = user !== null;
  const { roles, query } = useInstanceRoleChoices(open && rights.roles);
  const assignment = useAdminUserRoleAssignment();
  const [failure, setFailure] = useState<string | null>(null);
  useEffect(() => {
    if (!open) setFailure(null);
  }, [open]);

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={user ? `Instance roles for ${adminUserName(user)}` : 'Instance roles'}
      description="Instance roles grant administrative permissions across the whole instance."
      actions={
        <Button variant="ghost" onClick={onClose}>
          Done
        </Button>
      }
    >
      <Stack gap="md">
        {user?.role === 'OWNER' && (
          <Alert severity="info">
            This account is an instance owner and already has every permission. Additional roles apply if they become a
            regular user.
          </Alert>
        )}
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        {query.isPending ? (
          <Text tone="secondary">Loading roles…</Text>
        ) : query.isError ? (
          <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
            Couldn&apos;t load the instance roles.
          </Alert>
        ) : roles.length === 0 ? (
          <Text tone="secondary">No instance roles yet. Create one on the Roles page.</Text>
        ) : (
          user !== null && (
            <div role="group" aria-label="Instance roles">
              {roles.map((role) => (
                <RoleToggle
                  key={role.id}
                  roleId={role.id}
                  roleName={role.name}
                  permissionTotal={role.actions.length}
                  userId={user.id}
                  userName={adminUserName(user)}
                  self={user.id === rights.actorId}
                  assign={assignment.assign}
                  remove={assignment.remove}
                  saving={assignment.saving}
                  onFailure={setFailure}
                />
              ))}
            </div>
          )
        )}
      </Stack>
    </Dialog>
  );
}

function RoleToggle({
  roleId,
  roleName,
  permissionTotal,
  userId,
  userName,
  self,
  assign,
  remove,
  saving,
  onFailure,
}: {
  roleId: string;
  roleName: string;
  permissionTotal: number;
  userId: string;
  userName: string;
  /** The row is the acting admin's own account: turning the role off can lock them out. */
  self: boolean;
  assign(userId: string, roleId: string): Promise<void>;
  remove(userId: string, roleId: string): Promise<void>;
  saving: boolean;
  onFailure(message: string | null): void;
}): JSX.Element {
  const { userIds, query } = useInstanceRoleUsers(roleId, true);
  const [working, setWorking] = useState(false);
  const assigned = userIds?.has(userId) ?? false;
  const confirm = useConfirmDestructive({
    title: `Remove ${roleName} from ${self ? 'yourself' : userName}?`,
    description: self
      ? "You'll lose this role's access straight away. Only an owner can give it back."
      : `${userName} keeps the permissions their other roles grant.`,
    confirmLabel: 'Remove role',
    run: async () => {
      await remove(userId, roleId);
    },
    errorMessage: (error) => {
      logger.error('Failed to change an instance role:', error);
      return getErrorMessage(error, "Couldn't change the role. Try again.");
    },
  });
  const toggle = async (on: boolean) => {
    if (!on) {
      confirm.request();
      return;
    }
    setWorking(true);
    onFailure(null);
    try {
      await assign(userId, roleId);
    } catch (error) {
      logger.error('Failed to change an instance role:', error);
      onFailure(getErrorMessage(error, "Couldn't change the role. Try again."));
    } finally {
      setWorking(false);
    }
  };
  return (
    <>
      <Switch
        label={roleName}
        description={permissionCount(permissionTotal)}
        checked={assigned}
        disabled={query.isPending || saving || working}
        onChange={(on) => void toggle(on)}
      />
      {confirm.dialog}
    </>
  );
}

const PASSWORD_CHARSET = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*';

function generatePassword(length = 16): string {
  const values = new Uint32Array(length);
  crypto.getRandomValues(values);
  return Array.from(values, (value) => PASSWORD_CHARSET[value % PASSWORD_CHARSET.length]).join('');
}

function ResetPasswordDialog({
  user,
  passwords,
  onClose,
}: {
  user: AdminUserEntity | null;
  /** Whether password sign-in is on. */
  passwords: boolean;
  onClose(): void;
}): JSX.Element {
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [visible, setVisible] = useState(false);
  const [success, setSuccess] = useState(false);
  /** The password the server now has, kept on screen (and copyable) until the dialog closes. */
  const [savedPassword, setSavedPassword] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const { setPassword: save, resetPassword, saving } = useAdminUserActions();

  useEffect(() => {
    setPassword('');
    setConfirm('');
    setVisible(false);
    setSuccess(false);
    setSavedPassword(null);
    setCopied(false);
    setFailure(null);
  }, [user?.id]);

  const close = () => {
    setPassword('');
    setConfirm('');
    setVisible(false);
    setSuccess(false);
    setSavedPassword(null);
    setCopied(false);
    setFailure(null);
    // The plaintext must not stay in the mutation cache after the dialog that set it goes.
    resetPassword();
    onClose();
  };

  const copyPassword = async (value: string) => {
    try {
      await copyToClipboard(value);
      setCopied(true);
    } catch (error) {
      logger.error('Failed to copy a password:', error);
      setCopied(false);
    }
  };

  const tooShort = password.length > 0 && password.length < 8;
  const tooLong = password.length > 128;
  const mismatch = confirm.length > 0 && password !== confirm;
  const canSubmit = password.length >= 8 && !tooLong && password === confirm && !saving && !success;

  const submit = async () => {
    if (user === null) return;
    setFailure(null);
    try {
      await save(user.id, password);
      setSavedPassword(password);
      setSuccess(true);
    } catch (error) {
      logger.error('Failed to reset a password:', error);
      setFailure(getErrorMessage(error, "Couldn't reset the password. Try again."));
    }
  };

  return (
    <Dialog
      open={user !== null}
      onClose={() => {
        if (!saving) close();
      }}
      title={user ? `Reset password for ${adminUserName(user)}` : 'Reset password'}
      description="Their sessions are signed out. Signed-in devices stay active until their current token expires (up to an hour)."
      actions={
        success ? (
          <Button variant="primary" onClick={close}>
            Close
          </Button>
        ) : (
          <>
            <Button variant="ghost" onClick={close} disabled={saving}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={!canSubmit}>
              Reset password
            </Button>
          </>
        )
      }
    >
      {success ? (
        <Stack gap="md">
          <Alert severity="success">
            {passwords
              ? 'Password updated. The user can sign in with it now.'
              : 'Password updated. Password sign-in is off, so they can only use it to connect their account to your provider.'}
          </Alert>
          {savedPassword !== null && (
            <Stack gap="sm">
              <Text variant="name" as="p">
                {savedPassword}
              </Text>
              <Button
                variant="soft"
                size="sm"
                startIcon={<Icon name="Copy" size="sm" />}
                onClick={() => void copyPassword(savedPassword)}
              >
                {copied ? 'Copied' : 'Copy password'}
              </Button>
            </Stack>
          )}
        </Stack>
      ) : (
        <Stack gap="md">
          {failure !== null && <Alert severity="danger">{failure}</Alert>}
          <PasswordField
            label="New password"
            value={password}
            onChange={setPassword}
            autoComplete="new-password"
            name="new-password"
            visible={visible}
            onVisibilityChange={setVisible}
            error={tooShort || tooLong ? (tooShort ? 'At least 8 characters.' : 'At most 128 characters.') : undefined}
            helper="8 to 128 characters."
          />
          <PasswordField
            label="Confirm password"
            value={confirm}
            onChange={setConfirm}
            autoComplete="new-password"
            name="confirm-password"
            visible={visible}
            onVisibilityChange={setVisible}
            error={mismatch ? 'The passwords do not match.' : undefined}
          />
          <Stack gap="sm" direction="row" wrap>
            <Button
              variant="soft"
              size="sm"
              onClick={() => {
                const generated = generatePassword();
                setPassword(generated);
                setConfirm(generated);
                setVisible(true);
                setCopied(false);
              }}
            >
              Generate a password
            </Button>
            <Button
              variant="soft"
              size="sm"
              startIcon={<Icon name="Copy" size="sm" />}
              disabled={password === ''}
              onClick={() => void copyPassword(password)}
            >
              {copied ? 'Copied' : 'Copy password'}
            </Button>
          </Stack>
        </Stack>
      )}
    </Dialog>
  );
}
