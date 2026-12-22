/**
 * The role editor (#848 C4, U3b), from Roles' Create and Edit: the name (fixed for the default roles), every permission
 * as a switch row with a plain label and a one-line description, grouped under headings and filtered by a search
 * field, and the role's people when the user may assign it (`UPDATE_MEMBER`). A count of the chosen permissions is
 * shown once. Save sends the
 * permission set with the one it opened with, and the name if it changed; the sheet stays open with the server's words
 * on failure.
 */
import { useState, type JSX } from 'react';
import {
  Alert,
  Avatar,
  Button,
  Checkbox,
  IconButton,
  ListRow,
  Sheet,
  Skeleton,
  Stack,
  Switch,
  Text,
  TextField,
  personColour,
  useToasts,
} from '../../../../kit';
import {
  PERMISSION_ACTIONS,
  ROLE_NAME_MAX,
  permissionGroups,
  roleNameError,
  roleSaveMessage,
  useCommunityMembers,
  useRoleAdmin,
  useRoleMemberChanges,
  useRoleMembers,
  type CommunityPerson,
} from '../../../../data/communityPeople';
import type { RoleDto } from '../../../../api-client/types.gen';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { MERGED_ROLE_MESSAGE } from '../../../../utils/concurrentEdits';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';

function PersonAvatar({ person }: { person: CommunityPerson }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(person.avatarFileId);
  return <Avatar decorative name={person.name} src={blobUrl ?? undefined} colour={personColour(person.userId)} size="sm" />;
}

const secondaryOf = (person: CommunityPerson) => (person.username && person.username !== person.name ? `@${person.username}` : undefined);

/** A role's people: the ones it is given to now, with Remove, and a search over the community for the ones to add. */
function RoleMembersPanel({ communityId, role }: { communityId: string; role: RoleDto }): JSX.Element {
  const { people: held, query } = useRoleMembers(communityId, role.id);
  const { members, query: membersQuery } = useCommunityMembers(communityId);
  const { assign, unassign } = useRoleMemberChanges(communityId);
  const [search, setSearch] = useState('');
  const [working, setWorking] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const heldIds = new Set(held.map((person) => person.userId));
  const addable = members
    .filter((member) => !heldIds.has(member.userId))
    .map((member) => ({
      userId: member.userId,
      name: member.user?.displayName || member.user?.username || 'Deleted user',
      username: member.user?.username ?? '',
      avatarFileId: member.user?.avatarUrl ?? null,
    }))
    .filter((person) => {
      const needle = search.trim().toLocaleLowerCase();
      return needle === '' || person.name.toLocaleLowerCase().includes(needle) || person.username.toLocaleLowerCase().includes(needle);
    });

  const change = async (run: () => Promise<void>) => {
    setWorking(true);
    setFailure(null);
    try {
      await run();
    } catch (error) {
      logger.error('Failed to change a role member:', error);
      setFailure(getErrorMessage(error, "Couldn't change this role's people. Try again."));
    } finally {
      setWorking(false);
    }
  };

  let heldBody: JSX.Element;
  if (query.isPending) {
    heldBody = (
      <div role="status" aria-label="Loading this role's members">
        <Skeleton shape="text" lines={2} />
      </div>
    );
  } else if (query.isError) {
    heldBody = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load this role&apos;s members.
      </Alert>
    );
  } else if (held.length === 0) {
    heldBody = (
      <Text tone="secondary" as="p">
        No one has this role yet.
      </Text>
    );
  } else {
    heldBody = (
      <div role="list" aria-label={`People with the ${role.name} role`}>
        {held.map((person) => (
          <div role="listitem" key={person.userId}>
            <ListRow
              size="lg"
              primary={person.name}
              secondary={secondaryOf(person)}
              leading={<PersonAvatar person={person} />}
              trailing={
                <IconButton
                  icon="X"
                  label={`Remove ${person.name} from ${role.name}`}
                  size="sm"
                  disabled={working}
                  onClick={() => void change(() => unassign(person.userId, role.id))}
                />
              }
            />
          </div>
        ))}
      </div>
    );
  }

  return (
    <Stack gap="sm">
      <Text variant="section" as="h3">
        Members
      </Text>
      {failure !== null && <Alert severity="danger">{failure}</Alert>}
      {heldBody}
      <TextField
        label="Search members to add"
        labelHidden
        type="search"
        startIcon="Search"
        placeholder="Search members to add"
        value={search}
        onChange={setSearch}
      />
      {membersQuery.isError ? (
        <Alert severity="danger" action={{ label: 'Try again', onClick: () => void membersQuery.refetch() }}>
          Couldn&apos;t load the community&apos;s members to add.
        </Alert>
      ) : addable.length === 0 ? (
        <Text tone="secondary" as="p">
          {search.trim() === '' ? 'Everyone in the community has this role.' : `No one called “${search.trim()}” can be added.`}
        </Text>
      ) : (
        <div role="list" aria-label="Members to add">
          {addable.map((person) => (
            <div role="listitem" key={person.userId}>
              <ListRow
                size="lg"
                primary={person.name}
                secondary={secondaryOf(person)}
                leading={<PersonAvatar person={person} />}
                trailing={
                  <Button variant="soft" size="sm" disabled={working} onClick={() => void change(() => assign(person.userId, role.id))}>
                    Add
                  </Button>
                }
              />
            </div>
          ))}
        </div>
      )}
    </Stack>
  );
}

export interface RoleEditorDialogProps {
  communityId: string;
  /** Null: a new role. */
  role: RoleDto | null;
  open: boolean;
  onClose(): void;
  /** `UPDATE_MEMBER`: the people section shows. */
  canAssign: boolean;
}

export function RoleEditorDialog({ communityId, role, open, onClose, canAssign }: RoleEditorDialogProps): JSX.Element {
  const { create, update, creating, saving } = useRoleAdmin(communityId);
  const toasts = useToasts();
  const [name, setName] = useState(role?.name ?? '');
  const [touched, setTouched] = useState(false);
  const [tried, setTried] = useState(false);
  const [search, setSearch] = useState('');
  const [actions, setActions] = useState<ReadonlySet<string>>(() => new Set(role?.actions ?? []));
  const [failure, setFailure] = useState<string | null>(null);
  const busy = creating || saving;
  const nameError = roleNameError(name);
  const groups = permissionGroups(search);

  const close = () => {
    if (busy) return;
    onClose();
  };
  const toggle = (action: string, on: boolean) => {
    setActions((was) => {
      const next = new Set(was);
      if (on) next.add(action);
      else next.delete(action);
      return next;
    });
  };
  const toggleGroup = (group: readonly { action: string }[], on: boolean) => {
    setActions((was) => {
      const next = new Set(was);
      for (const row of group) {
        if (on) next.add(row.action);
        else next.delete(row.action);
      }
      return next;
    });
  };
  const submit = async () => {
    setTried(true);
    if (nameError !== null || actions.size === 0) return;
    setFailure(null);
    const draft = { name, actions: [...actions] };
    try {
      if (role === null) {
        await create(draft);
        toasts.show({ id: 'role-created', tone: 'positive', message: `Created ${name.trim()}` });
      } else {
        const merged = await update(role, draft);
        toasts.show({ id: 'role-saved', tone: 'positive', message: merged ? MERGED_ROLE_MESSAGE : `Saved ${name.trim()}` });
      }
      onClose();
    } catch (error) {
      logger.error('Failed to save a role:', error);
      setFailure(roleSaveMessage(error, role === null ? 'create' : 'save'));
    }
  };

  return (
    <Sheet
      open={open}
      onClose={close}
      title={role === null ? 'Create role' : `Edit ${role.name}`}
      size="lg"
      top={
        <TextField
          label="Search permissions"
          labelHidden
          type="search"
          startIcon="Search"
          placeholder="Search permissions"
          value={search}
          onChange={setSearch}
          disabled={busy}
        />
      }
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={busy}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={busy} disabled={nameError !== null || actions.size === 0}>
            {role === null ? 'Create role' : 'Save changes'}
          </Button>
        </>
      }
    >
      <Stack gap="lg">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        <TextField
          label="Role name"
          value={name}
          onChange={(next) => {
            setName(next);
            setTouched(true);
          }}
          error={touched || tried ? (nameError ?? undefined) : undefined}
          helper={role?.isDefault ? 'Default roles keep their name.' : undefined}
          required
          maxLength={ROLE_NAME_MAX + 20}
          disabled={busy || role?.isDefault === true}
        />
        {role?.isDefault === true && (
          <Alert severity="info">This is a default role. You can change its permissions, but not its name, and it can&apos;t be deleted.</Alert>
        )}
        <Stack gap="sm">
          <Text variant="section" as="h3">
            Permissions
          </Text>
          <Text tone="secondary" as="p">
            {actions.size} of {PERMISSION_ACTIONS.length} permissions
          </Text>
          {actions.size === 0 && <Alert severity="warning">A role needs at least one permission.</Alert>}
          {groups.length === 0 ? (
            <Text tone="secondary" as="p">
              No permissions match “{search.trim()}”.
            </Text>
          ) : (
            <div role="group" aria-label="Permissions">
              <Stack gap="lg">
                {groups.map((group) => {
                  const chosen = group.actions.filter((row) => actions.has(row.action)).length;
                  const all = chosen === group.actions.length;
                  return (
                    <Stack gap="xs" key={group.title}>
                      <Text variant="name" as="h4">
                        {group.title}
                      </Text>
                      <Checkbox
                        label={`All ${group.title.toLocaleLowerCase()}`}
                        checked={all}
                        indeterminate={chosen > 0 && !all}
                        onChange={(on) => toggleGroup(group.actions, on)}
                        disabled={busy}
                      />
                      {group.actions.map((row) => (
                        <Switch
                          key={row.action}
                          label={row.label}
                          description={row.description}
                          checked={actions.has(row.action)}
                          onChange={(on) => toggle(row.action, on)}
                          disabled={busy}
                        />
                      ))}
                    </Stack>
                  );
                })}
              </Stack>
            </div>
          )}
        </Stack>
        {role !== null && canAssign && <RoleMembersPanel communityId={communityId} role={role} />}
      </Stack>
    </Sheet>
  );
}
