/**
 * Community settings > Roles (#848 C4, U3b): the community's roles in rank order, each with how many members hold it,
 * a Default tag on the built-in ones, and Edit / Delete / Move up / Move down as the user's actions allow. Create role
 * and Reset defaults sit at the top. The default roles keep their name and cannot be deleted; Member is fixed last and
 * every move leaves it there. A phone gathers a row's controls into one More menu. Everything acts at once.
 */
import { useRef, useState, type JSX } from 'react';
import {
  Alert,
  Button,
  ColourDot,
  Dialog,
  Icon,
  IconButton,
  ListRow,
  Menu,
  Pill,
  Skeleton,
  Stack,
  Text,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
  type MenuEntry,
} from '../../../../kit';
import {
  canDeleteRole,
  isMemberRole,
  moveRoleOrder,
  useCommunityRoles,
  useRoleAdmin,
  useRoleMemberCounts,
  type RoleAdminRights,
} from '../../../../data/communityPeople';
import type { RoleDto } from '../../../../api-client/types.gen';
import { logger } from '../../../../utils/logger';
import { SectionHeading } from '../settings/parts';
import { RoleEditorDialog } from './RoleEditorDialog';

interface RowActions {
  onMove(role: RoleDto, direction: 'up' | 'down'): void;
  onEdit(role: RoleDto): void;
  onDelete(role: RoleDto): void;
}

function RoleRowMenu({ role, items }: { role: RoleDto; items: MenuEntry[] }): JSX.Element {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const label = `More for ${role.name}`;
  return (
    <>
      <IconButton
        ref={button}
        icon="Ellipsis"
        label={label}
        size="md"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((was) => !was)}
      />
      <Menu
        open={open}
        anchor={button.current}
        onClose={() => setOpen(false)}
        label={label}
        placement="bottom-end"
        items={items.map((item) =>
          'onSelect' in item
            ? {
                ...item,
                onSelect: () => {
                  setOpen(false);
                  item.onSelect();
                },
              }
            : item,
        )}
      />
    </>
  );
}

function ResetDefaultsDialog({ communityId, open, onClose }: { communityId: string; open: boolean; onClose(): void }): JSX.Element {
  const { resetDefaults, resetting } = useRoleAdmin(communityId);
  const toasts = useToasts();
  const [failure, setFailure] = useState<string | null>(null);

  const close = () => {
    if (resetting) return;
    setFailure(null);
    onClose();
  };
  const submit = async () => {
    setFailure(null);
    try {
      await resetDefaults();
      toasts.show({ id: 'roles-reset', tone: 'positive', message: 'Default roles reset' });
      onClose();
    } catch (error) {
      logger.error('Failed to reset the default roles:', error);
      setFailure("Couldn't reset the default roles. Try again.");
    }
  };

  return (
    <Dialog
      open={open}
      onClose={close}
      title="Reset default roles?"
      description="Community Admin, Moderator and Member go back to their original permissions. Custom roles and who has them stay as they are."
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={resetting}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={resetting}>
            Reset defaults
          </Button>
        </>
      }
    >
      {failure !== null ? <Alert severity="danger">{failure}</Alert> : undefined}
    </Dialog>
  );
}

export function RolesSection({ communityId, rights }: { communityId: string; rights: RoleAdminRights }): JSX.Element {
  const { roles, query } = useCommunityRoles(communityId, { enabled: rights.read });
  const { counts, status: countsStatus } = useRoleMemberCounts(communityId, { enabled: rights.read });
  const { remove, reorder, moving } = useRoleAdmin(communityId);
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const [editor, setEditor] = useState<{ role: RoleDto | null } | null>(null);
  const [resetting, setResetting] = useState(false);
  const [target, setTarget] = useState<RoleDto | null>(null);
  const confirm = useConfirmDestructive({
    title: `Delete ${target?.name ?? 'this role'}?`,
    description: "Anyone who has it loses its permissions. This can't be undone.",
    confirmLabel: 'Delete role',
    run: async () => {
      if (target !== null) await remove(target.id);
    },
    errorMessage: (error) => {
      logger.error('Failed to delete a role:', error);
      return "Couldn't delete the role. Try again.";
    },
    onDone: () => toasts.show({ id: 'role-deleted', tone: 'positive', message: `Deleted ${target?.name ?? 'the role'}` }),
  });
  const movable = roles.filter((role) => !isMemberRole(role));

  const actions: RowActions = {
    onMove: (role, direction) => {
      const order = moveRoleOrder(roles, role.id, direction);
      if (order === null) return;
      reorder(order).catch((error: unknown) => {
        logger.error('Failed to move a role:', error);
        toasts.show({ id: 'role-move', tone: 'danger', message: `Couldn't move ${role.name}. Try again.` });
      });
    },
    onEdit: (role) => setEditor({ role }),
    onDelete: (role) => {
      setTarget(role);
      confirm.request();
    },
  };

  let body: JSX.Element;
  if (!rights.read) {
    body = <Alert severity="info">You don&apos;t have permission to view roles in this community.</Alert>;
  } else if (query.isPending) {
    body = (
      <div role="status" aria-label="Loading roles">
        <Stack gap="sm">
          {[0, 1, 2, 3].map((row) => (
            <Skeleton key={row} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  } else if (query.isError && roles.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the roles.
      </Alert>
    );
  } else if (roles.length === 0) {
    body = <Text tone="secondary">No roles yet. Create one to give people permissions.</Text>;
  } else {
    body = (
      <div role="list" aria-label="Roles">
        {roles.map((role) => {
          const members = counts.get(role.id) ?? 0;
          const movableIndex = movable.findIndex((entry) => entry.id === role.id);
          let trailing: JSX.Element | undefined = role.isDefault ? <Pill size="sm">Default</Pill> : undefined;
          if (phone) {
            const items: MenuEntry[] = [
              ...(rights.update && movableIndex !== -1
                ? [
                    { id: 'up', label: 'Move up', icon: 'ChevronUp' as const, disabled: movableIndex === 0 || moving, onSelect: () => actions.onMove(role, 'up') },
                    {
                      id: 'down',
                      label: 'Move down',
                      icon: 'ChevronDown' as const,
                      disabled: movableIndex === movable.length - 1 || moving,
                      onSelect: () => actions.onMove(role, 'down'),
                    },
                  ]
                : []),
              ...(rights.update ? [{ id: 'edit', label: 'Edit role', icon: 'Pencil' as const, onSelect: () => actions.onEdit(role) }] : []),
              ...(canDeleteRole(role, rights)
                ? [{ id: 'delete', label: 'Delete role', icon: 'Trash2' as const, tone: 'danger' as const, onSelect: () => actions.onDelete(role) }]
                : []),
            ];
            trailing = (
              <>
                {trailing}
                {items.length > 0 && <RoleRowMenu role={role} items={items} />}
              </>
            );
          } else if (rights.update || canDeleteRole(role, rights)) {
            trailing = (
              <>
                {trailing}
                {rights.update && movableIndex !== -1 && (
                  <>
                    <IconButton icon="ChevronUp" label={`Move ${role.name} up`} size="sm" disabled={movableIndex === 0 || moving} onClick={() => actions.onMove(role, 'up')} />
                    <IconButton
                      icon="ChevronDown"
                      label={`Move ${role.name} down`}
                      size="sm"
                      disabled={movableIndex === movable.length - 1 || moving}
                      onClick={() => actions.onMove(role, 'down')}
                    />
                  </>
                )}
                {rights.update && <IconButton icon="Pencil" label={`Edit ${role.name}`} size="sm" onClick={() => actions.onEdit(role)} />}
                {canDeleteRole(role, rights) && <IconButton icon="Trash2" label={`Delete ${role.name}`} size="sm" onClick={() => actions.onDelete(role)} />}
              </>
            );
          }
          return (
            <div role="listitem" key={role.id}>
              <ListRow
                size="lg"
                primary={role.name}
                secondary={
                  countsStatus === 'error'
                    ? `${role.actions.length} ${role.actions.length === 1 ? 'permission' : 'permissions'}`
                    : `${members} ${members === 1 ? 'member' : 'members'} · ${role.actions.length} ${role.actions.length === 1 ? 'permission' : 'permissions'}`
                }
                leading={role.colour ? <ColourDot colour={role.colour} /> : <Icon name="Shield" size="md" tone="secondary" />}
                trailing={trailing}
              />
            </div>
          );
        })}
      </div>
    );
  }

  return (
    <Stack gap="lg">
      <SectionHeading title="Roles" description="Ranks and permissions. People get a role's permissions while they hold it." />
      {rights.read && (rights.create || rights.update) && (
        <Stack gap="sm" direction="row" wrap>
          {rights.create && (
            <Button variant="primary" startIcon={<Icon name="Plus" size="sm" />} onClick={() => setEditor({ role: null })}>
              Create role
            </Button>
          )}
          {rights.update && (
            <Button variant="soft" onClick={() => setResetting(true)}>
              Reset defaults
            </Button>
          )}
        </Stack>
      )}
      {body}
      {editor !== null && (
        <RoleEditorDialog
          key={editor.role?.id ?? 'new'}
          communityId={communityId}
          role={editor.role}
          open
          onClose={() => setEditor(null)}
          canAssign={rights.assign}
        />
      )}
      <ResetDefaultsDialog communityId={communityId} open={resetting} onClose={() => setResetting(false)} />
      {confirm.dialog}
    </Stack>
  );
}
