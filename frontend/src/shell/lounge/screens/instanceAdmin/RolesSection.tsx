/**
 * Instance admin > Roles (#848 C4): the instance-level roles, their permissions and their members. Creating, editing
 * and deleting roles needs `UPDATE_INSTANCE_SETTINGS`; a role's members need `READ_USER`, and taking one away
 * `UPDATE_USER`. Every permission is the shared label, never the raw action.
 */
import { useState, type JSX } from 'react';
import {
  Alert,
  Button,
  Checkbox,
  Dialog,
  Icon,
  IconButton,
  ListRow,
  Pill,
  Stack,
  Text,
  TextField,
  useConfirmDestructive,
  useToasts,
} from '../../../../kit';
import type { RbacAction, RoleDto } from '../../../../api-client/types.gen';
import {
  INSTANCE_ADMIN_ACTIONS,
  INSTANCE_ADMIN_CATEGORIES,
  isDefaultInstanceRole,
  permissionCount,
  useInstanceRoleEditor,
  useInstanceRoleMembers,
  useInstanceRoles,
  useRemoveInstanceRoleMember,
} from '../../../../data/adminRoles';
import type { AdminRolesRights } from '../../../../data/instanceAdmin';
import { ACTION_LABELS } from '../../../../constants/rbacActions';
import { MERGED_ROLE_MESSAGE } from '../../../../utils/concurrentEdits';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { AdminHeading, EmptyLine, LoadError, LoadingRows, NoAccess } from './parts';

interface RoleDraft {
  name: string;
  actions: RbacAction[];
}

const draftFor = (role: RoleDto | null): RoleDraft => ({
  name: role?.name ?? '',
  actions: [...(role?.actions ?? [])],
});

export function RolesSection({ rights, onBack }: { rights: AdminRolesRights; onBack: () => void }): JSX.Element {
  const { roles, query } = useInstanceRoles(rights.read);
  const { create, update, remove, saving } = useInstanceRoleEditor();
  const toasts = useToasts();
  const [openRole, setOpenRole] = useState<string | null>(null);
  const [editor, setEditor] = useState<{ role: RoleDto | null } | null>(null);
  const [deleting, setDeleting] = useState<RoleDto | null>(null);

  const confirm = useConfirmDestructive({
    title: deleting ? `Delete ${deleting.name}?` : 'Delete this role?',
    description: 'Everyone with this role loses its permissions. This cannot be undone.',
    confirmLabel: 'Delete role',
    run: async () => {
      if (deleting !== null) await remove(deleting.id);
    },
    errorMessage: (error) => {
      logger.error('Failed to delete a role:', error);
      return getErrorMessage(error, "Couldn't delete the role. Try again.");
    },
    onDone: () => {
      if (deleting !== null) toasts.show({ id: 'admin-role-deleted', tone: 'positive', message: `Deleted ${deleting.name}` });
      setDeleting(null);
    },
  });

  if (!rights.read) return <NoAccess title="Roles" onBack={onBack} />;

  let body: JSX.Element;
  if (query.isPending) {
    body = <LoadingRows label="Loading instance roles" rows={4} />;
  } else if (query.isError && roles.length === 0) {
    body = <LoadError title="Roles" onRetry={() => void query.refetch()} />;
  } else if (roles.length === 0) {
    body = <EmptyLine>No instance roles yet. Create one to share admin permissions.</EmptyLine>;
  } else {
    body = (
      <Stack gap="sm">
        {roles.map((role) => (
          <Stack gap="xs" key={role.id}>
            <ListRow
              primary={role.name}
              secondary={permissionCount(role.actions.length)}
              selected={openRole === role.id}
              onClick={() => setOpenRole((was) => (was === role.id ? null : role.id))}
              trailing={
                <>
                  {isDefaultInstanceRole(role) && (
                    <Pill size="sm" tone="accent">
                      Default
                    </Pill>
                  )}
                  {rights.write && (
                    <>
                      <IconButton
                        icon="Pencil"
                        label={`Edit ${role.name}`}
                        size="sm"
                        onClick={() => setEditor({ role })}
                      />
                      {!isDefaultInstanceRole(role) && (
                        <IconButton
                          icon="Trash2"
                          label={`Delete ${role.name}`}
                          size="sm"
                          onClick={() => {
                            setDeleting(role);
                            confirm.request();
                          }}
                        />
                      )}
                    </>
                  )}
                </>
              }
            />
            {openRole === role.id && <RoleDetail role={role} rights={rights} />}
          </Stack>
        ))}
      </Stack>
    );
  }

  return (
    <Stack gap="lg">
      <AdminHeading title="Roles" description="Instance roles grant administrative permissions across the whole instance." />
      {rights.write && (
        <Stack gap="sm" direction="row" wrap>
          <Button variant="primary" startIcon={<Icon name="Plus" size="sm" />} onClick={() => setEditor({ role: null })}>
            Create role
          </Button>
        </Stack>
      )}
      {body}
      {editor !== null && (
        <RoleEditorDialog
          role={editor.role}
          rights={rights}
          saving={saving}
          onCancel={() => setEditor(null)}
          onSave={async (draft) => {
            try {
              let message = `Created ${draft.name}`;
              if (editor.role === null) await create(draft.name, draft.actions);
              else message = (await update(editor.role, draft.name, draft.actions)) ? MERGED_ROLE_MESSAGE : `Saved ${draft.name}`;
              toasts.show({ id: 'admin-role-saved', tone: 'positive', message });
              setEditor(null);
            } catch (error) {
              logger.error('Failed to save a role:', error);
              throw error;
            }
          }}
        />
      )}
      {confirm.dialog}
    </Stack>
  );
}

function RoleDetail({ role, rights }: { role: RoleDto; rights: AdminRolesRights }): JSX.Element {
  const { members, query } = useInstanceRoleMembers(role.id, rights.readUsers);
  const { remove, removing } = useRemoveInstanceRoleMember(role.id);
  const [removingUser, setRemovingUser] = useState<{ userId: string; name: string } | null>(null);
  const toasts = useToasts();
  const removingSelf = removingUser !== null && removingUser.userId === rights.actorId;
  const confirm = useConfirmDestructive({
    title: removingUser
      ? `Remove ${removingSelf ? 'yourself' : removingUser.name} from ${role.name}?`
      : 'Remove this member?',
    description: removingSelf
      ? "You'll lose this role's access straight away. Only an owner can give it back."
      : 'They keep the permissions their other roles grant.',
    confirmLabel: 'Remove role',
    run: async () => {
      if (removingUser !== null) await remove(removingUser.userId);
    },
    errorMessage: (error) => {
      logger.error('Failed to remove a role from an account:', error);
      return getErrorMessage(error, "Couldn't remove the role. Try again.");
    },
    onDone: () => {
      if (removingUser !== null) toasts.show({ id: 'admin-role-member-removed', tone: 'positive', message: `Removed ${removingUser.name}` });
      setRemovingUser(null);
    },
  });

  let body: JSX.Element;
  if (!rights.readUsers) {
    body = <Text tone="secondary">You can&apos;t see who has this role.</Text>;
  } else if (query.isPending) {
    body = <Text tone="secondary">Loading members…</Text>;
  } else if (query.isError) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load this role&apos;s members.
      </Alert>
    );
  } else if (members.length === 0) {
    body = <Text tone="secondary">No one has this role yet.</Text>;
  } else {
    body = (
      <div role="list" aria-label={`${role.name} members`}>
        {members.map((member) => {
          const name = member.displayName || member.username;
          return (
            <div role="listitem" key={member.userId}>
              <ListRow
                primary={name}
                secondary={`@${member.username}`}
                trailing={
                  rights.assign ? (
                    <IconButton
                      icon="X"
                      label={`Remove ${name} from ${role.name}`}
                      size="sm"
                      disabled={removing}
                      onClick={() => {
                        setRemovingUser({ userId: member.userId, name });
                        confirm.request();
                      }}
                    />
                  ) : undefined
                }
              />
            </div>
          );
        })}
      </div>
    );
  }

  return (
    <Stack gap="sm">
      <Text variant="name" as="h4">
        Permissions
      </Text>
      <Stack gap="xs" direction="row" wrap>
        {role.actions.map((action) => (
          <Pill key={action} size="sm">
            {ACTION_LABELS[action]}
          </Pill>
        ))}
      </Stack>
      <Text variant="name" as="h4">
        Members
      </Text>
      {body}
      {confirm.dialog}
    </Stack>
  );
}

function RoleEditorDialog({
  role,
  rights,
  saving,
  onCancel,
  onSave,
}: {
  role: RoleDto | null;
  rights: AdminRolesRights;
  saving: boolean;
  onCancel(): void;
  onSave(draft: RoleDraft): Promise<void>;
}): JSX.Element {
  const [draft, setDraft] = useState<RoleDraft>(() => draftFor(role));
  const [failure, setFailure] = useState<string | null>(null);

  const isDefault = role !== null && isDefaultInstanceRole(role);
  const canSave = rights.write && draft.name.trim() !== '' && draft.actions.length > 0 && !saving;
  const toggle = (action: RbacAction, on: boolean) =>
    setDraft((was) => ({
      ...was,
      actions: on ? [...new Set([...was.actions, action])] : was.actions.filter((entry) => entry !== action),
    }));
  const toggleCategory = (category: string, on: boolean) => {
    const actions = INSTANCE_ADMIN_ACTIONS.filter((entry) => entry.category === category).map((entry) => entry.action);
    setDraft((was) => ({
      ...was,
      actions: on ? [...new Set([...was.actions, ...actions])] : was.actions.filter((entry) => !actions.includes(entry)),
    }));
  };

  const submit = async () => {
    setFailure(null);
    try {
      await onSave(draft);
    } catch (error) {
      setFailure(getErrorMessage(error, "Couldn't save the role. Try again."));
    }
  };

  return (
    <Dialog
      open
      onClose={onCancel}
      title={role === null ? 'Create instance role' : `Edit ${role.name}`}
      description="Pick what this role lets its members do."
      actions={
        <>
          <Button variant="ghost" onClick={onCancel} disabled={saving}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={!canSave}>
            {role === null ? 'Create role' : 'Save changes'}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        <TextField
          label="Role name"
          value={draft.name}
          onChange={(value) => setDraft((was) => ({ ...was, name: value }))}
          disabled={isDefault}
          helper={isDefault ? 'The default role’s name cannot change.' : undefined}
        />
        <div style={{ maxHeight: '55vh', overflowY: 'auto' }}>
          <Stack gap="md">
            {INSTANCE_ADMIN_CATEGORIES.map((category) => {
              const entries = INSTANCE_ADMIN_ACTIONS.filter((entry) => entry.category === category);
              const selected = entries.filter((entry) => draft.actions.includes(entry.action)).length;
              return (
                <Stack gap="xs" key={category}>
                  <Checkbox
                    label={category}
                    checked={selected === entries.length}
                    indeterminate={selected > 0 && selected < entries.length}
                    onChange={(on) => toggleCategory(category, on)}
                  />
                  <Stack gap="xs">
                    {entries.map((entry) => (
                      <Checkbox
                        key={entry.action}
                        label={entry.label}
                        description={entry.description}
                        checked={draft.actions.includes(entry.action)}
                        onChange={(on) => toggle(entry.action, on)}
                      />
                    ))}
                  </Stack>
                </Stack>
              );
            })}
          </Stack>
        </div>
      </Stack>
    </Dialog>
  );
}
