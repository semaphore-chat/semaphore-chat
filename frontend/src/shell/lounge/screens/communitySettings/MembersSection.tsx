/**
 * Community settings > Members (#848 C4, U3b): everyone in the community, searched by name or username, each row with
 * their picture, handle and role tags, and a More menu for what the user's actions allow: change roles
 * (`UPDATE_MEMBER`), remove (`DELETE_MEMBER`), kick (`KICK_USER`), time out (`TIMEOUT_USER`) and ban (`BAN_USER`), each
 * asking first with the kit's confirm. Add member (`CREATE_MEMBER`) lists the instance's accounts not in the community
 * yet, as the classic tab does. Everything acts at once.
 */
import { useMemo, useState, type JSX } from 'react';
import {
  Alert,
  Avatar,
  Button,
  Icon,
  IconButton,
  ListRow,
  Menu,
  Pill,
  Sheet,
  Skeleton,
  Stack,
  Switch,
  Text,
  TextField,
  personColour,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
  type MenuEntry,
} from '../../../../kit';
import {
  TIMEOUT_SECONDS,
  memberMatches,
  memberName,
  memberRoles,
  useAddableUsers,
  useCommunityMembers,
  useCommunityRoles,
  useMemberAdmin,
  useMemberRoles,
  useRoleMemberChanges,
  type CommunityPerson,
  type MemberAdminRights,
} from '../../../../data/communityPeople';
import type { MembershipResponseDto, RoleDto } from '../../../../api-client/types.gen';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { SectionHeading } from '../settings/parts';

function PersonAvatar({ person }: { person: CommunityPerson }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(person.avatarFileId);
  return <Avatar decorative name={person.name} src={blobUrl ?? undefined} colour={personColour(person.userId)} size="sm" />;
}

/** The highest role tag on a row, then how many more there are: the row's trailing slot has half the width. */
function RoleTags({ roles }: { roles: RoleDto[] }): JSX.Element | null {
  if (roles.length === 0) return null;
  const shown = roles.slice(0, 1);
  const extra = roles.length - shown.length;
  return (
    <>
      {shown.map((role) => (
        <Pill key={role.id} size="sm">
          {role.name}
        </Pill>
      ))}
      {extra > 0 && <Pill size="sm">{`+${extra}`}</Pill>}
    </>
  );
}

interface RoleAssignmentDialogProps {
  communityId: string;
  member: { userId: string; name: string };
  open: boolean;
  onClose(): void;
}

/** One member's roles, all switchable; Save assigns what is on and takes away what is off, as the classic dialog. */
function RoleAssignmentDialog({ communityId, member, open, onClose }: RoleAssignmentDialogProps): JSX.Element {
  const { roles } = useCommunityRoles(communityId);
  const { roleIds } = useMemberRoles(communityId, member.userId, { enabled: open });
  const { assign, unassign, saving } = useRoleMemberChanges(communityId);
  const toasts = useToasts();
  const [original, setOriginal] = useState<ReadonlySet<string> | null>(null);
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [failure, setFailure] = useState<string | null>(null);

  // The first load is the baseline; later refreshes do not wipe what the user has flipped.
  if (original === null && roleIds !== null) {
    setOriginal(new Set(roleIds));
    setPicked(new Set(roleIds));
  }

  const close = () => {
    if (saving) return;
    setFailure(null);
    onClose();
  };
  const toggle = (roleId: string, on: boolean) =>
    setPicked((was) => {
      const next = new Set(was);
      if (on) next.add(roleId);
      else next.delete(roleId);
      return next;
    });
  const submit = async () => {
    if (original === null) return;
    setFailure(null);
    try {
      for (const roleId of picked) if (!original.has(roleId)) await assign(member.userId, roleId);
      for (const roleId of original) if (!picked.has(roleId)) await unassign(member.userId, roleId);
      toasts.show({ id: 'member-roles', tone: 'positive', message: `Saved ${member.name}'s roles` });
      onClose();
    } catch (error) {
      logger.error("Failed to change a member's roles:", error);
      setFailure("Couldn't save the roles. Try again.");
    }
  };
  const dirty =
    original !== null && (picked.size !== original.size || [...picked].some((roleId) => !original.has(roleId)));

  return (
    <Sheet
      open={open}
      onClose={close}
      title={`Change roles for ${member.name}`}
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={saving}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={!dirty}>
            Save changes
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        <div role="group" aria-label="Roles">
          {roles.map((role) => (
            <Switch key={role.id} label={role.name} checked={picked.has(role.id)} onChange={(on) => toggle(role.id, on)} disabled={saving} />
          ))}
        </div>
      </Stack>
    </Sheet>
  );
}

interface AddMemberDialogProps {
  communityId: string;
  members: readonly MembershipResponseDto[];
  open: boolean;
  onClose(): void;
}

/** Add someone the community does not have yet (`CREATE_MEMBER`), from the instance's first page of accounts. */
function AddMemberDialog({ communityId, members, open, onClose }: AddMemberDialogProps): JSX.Element {
  const [search, setSearch] = useState('');
  const [failure, setFailure] = useState<string | null>(null);
  const memberUserIds = useMemo(() => new Set(members.map((member) => member.userId)), [members]);
  const { people, status, retry } = useAddableUsers(communityId, memberUserIds, { enabled: open });
  const { add, adding } = useMemberAdmin(communityId);
  const toasts = useToasts();
  const shown = people.filter((person) => {
    const needle = search.trim().toLocaleLowerCase();
    return needle === '' || person.name.toLocaleLowerCase().includes(needle) || person.username.toLocaleLowerCase().includes(needle);
  });

  const addOne = async (person: CommunityPerson) => {
    setFailure(null);
    try {
      await add(person.userId);
      toasts.show({ id: 'member-added', tone: 'positive', message: `Added ${person.name}` });
    } catch (error) {
      logger.error('Failed to add a member:', error);
      setFailure(getErrorMessage(error, "Couldn't add them. Try again."));
    }
  };

  let body: JSX.Element;
  if (status === 'pending') {
    body = (
      <div role="status" aria-label="Loading accounts">
        <Stack gap="xs">
          {[0, 1, 2].map((row) => (
            <Skeleton key={row} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  } else if (status === 'error') {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: retry }}>
        Couldn&apos;t load the instance&apos;s accounts.
      </Alert>
    );
  } else if (shown.length === 0) {
    body = (
      <Text tone="secondary" as="p">
        {search.trim() === '' ? 'Everyone on the first page is already here.' : `No one called “${search.trim()}” to add.`}
      </Text>
    );
  } else {
    body = (
      <div role="list" aria-label="Accounts to add">
        {shown.map((person) => (
          <div role="listitem" key={person.userId}>
            <ListRow
              size="lg"
              primary={person.name}
              secondary={person.username && person.username !== person.name ? `@${person.username}` : undefined}
              leading={<PersonAvatar person={person} />}
              trailing={
                <Button variant="soft" size="sm" disabled={adding} onClick={() => void addOne(person)}>
                  Add
                </Button>
              }
            />
          </div>
        ))}
      </div>
    );
  }

  return (
    <Sheet
      open={open}
      onClose={onClose}
      title="Add member"
      top={<TextField label="Search accounts" labelHidden type="search" startIcon="Search" placeholder="Search accounts" value={search} onChange={setSearch} />}
      actions={
        <Button variant="ghost" onClick={onClose}>
          Done
        </Button>
      }
    >
      <Stack gap="md">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        {body}
      </Stack>
    </Sheet>
  );
}

interface MemberRowProps {
  member: MembershipResponseDto;
  rights: MemberAdminRights;
  onChangeRoles(member: MembershipResponseDto): void;
  onModerate(kind: 'remove' | 'kick' | 'ban' | 'timeout', member: MembershipResponseDto): void;
}

function MemberRow({ member, rights, onChangeRoles, onModerate }: MemberRowProps): JSX.Element {
  const [open, setOpen] = useState(false);
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const phone = useWidthRange() === 'phone';
  const name = memberName(member);
  const person: CommunityPerson = {
    userId: member.userId,
    name,
    username: member.user?.username ?? '',
    avatarFileId: member.user?.avatarUrl ?? null,
  };
  const items: MenuEntry[] = [
    ...(rights.update ? [{ id: 'roles', label: 'Change roles', icon: 'Shield' as const, onSelect: () => onChangeRoles(member) }] : []),
    ...(rights.remove ? [{ id: 'remove', label: 'Remove from community', icon: 'X' as const, onSelect: () => onModerate('remove', member) }] : []),
    ...((rights.update || rights.remove) && (rights.kick || rights.timeout || rights.ban) ? [{ id: 'divide', divider: true as const }] : []),
    ...(rights.kick ? [{ id: 'kick', label: 'Kick', icon: 'LogOut' as const, onSelect: () => onModerate('kick', member) }] : []),
    ...(rights.timeout ? [{ id: 'timeout', label: 'Time out', icon: 'CircleAlert' as const, onSelect: () => onModerate('timeout', member) }] : []),
    ...(rights.ban ? [{ id: 'ban', label: 'Ban', icon: 'Lock' as const, tone: 'danger' as const, onSelect: () => onModerate('ban', member) }] : []),
  ];
  return (
    <div role="listitem">
      <ListRow
        size="lg"
        primary={name}
        secondary={person.username ? `@${person.username}` : undefined}
        leading={<PersonAvatar person={person} />}
        trailing={
          <>
            <RoleTags roles={memberRoles(member)} />
            {items.length > 0 && (
              <IconButton
                ref={setAnchor}
                icon="Ellipsis"
                label={`More for ${name}`}
                size={phone ? 'md' : 'sm'}
                aria-haspopup="menu"
                aria-expanded={open}
                onClick={() => setOpen((was) => !was)}
              />
            )}
          </>
        }
      />
      <Menu
        open={open}
        anchor={anchor}
        onClose={() => setOpen(false)}
        label={`More for ${name}`}
        placement="bottom-end"
        items={items.map((item) =>
          'divider' in item
            ? item
            : {
                ...item,
                onSelect: () => {
                  setOpen(false);
                  item.onSelect();
                },
              },
        )}
      />
    </div>
  );
}

export function MembersSection({ communityId, rights }: { communityId: string; rights: MemberAdminRights }): JSX.Element {
  const { members, query } = useCommunityMembers(communityId);
  const { remove, kick, ban, timeout } = useMemberAdmin(communityId);
  const toasts = useToasts();
  const [search, setSearch] = useState('');
  const [adding, setAdding] = useState(false);
  const [assignee, setAssignee] = useState<MembershipResponseDto | null>(null);
  const [action, setAction] = useState<{ kind: 'remove' | 'kick' | 'ban' | 'timeout'; member: MembershipResponseDto } | null>(null);
  const shown = members.filter((member) => memberMatches(member, search));
  const name = action ? memberName(action.member) : 'them';

  const texts: Record<'remove' | 'kick' | 'ban' | 'timeout', { title: string; description: string; label: string; done: string }> = {
    remove: {
      title: `Remove ${name}?`,
      description: 'They lose their roles and leave the community. They can join again with an invite.',
      label: 'Remove member',
      done: `Removed ${name}`,
    },
    kick: {
      title: `Kick ${name}?`,
      description: 'They leave the community now. They can join again with a new invite.',
      label: 'Kick',
      done: `Kicked ${name}`,
    },
    ban: {
      title: `Ban ${name}?`,
      description: "They can't rejoin unless someone unbans them.",
      label: 'Ban',
      done: `Banned ${name}`,
    },
    timeout: {
      title: `Time out ${name}?`,
      description: `They can't send messages for ${TIMEOUT_SECONDS / 60} minutes. They stay in the community.`,
      label: 'Time out',
      done: `Timed out ${name}`,
    },
  };
  const confirm = useConfirmDestructive({
    title: action ? texts[action.kind].title : 'Remove this member?',
    description: action ? texts[action.kind].description : 'They leave the community.',
    confirmLabel: action ? texts[action.kind].label : 'Remove member',
    run: async () => {
      if (action === null) return;
      const { kind, member } = action;
      if (kind === 'remove') await remove(member.userId);
      else if (kind === 'kick') await kick(member.userId);
      else if (kind === 'ban') await ban(member.userId);
      else await timeout(member.userId);
    },
    errorMessage: (error) => {
      logger.error('Failed to moderate a member:', error);
      return getErrorMessage(error, "Couldn't finish that. Try again.");
    },
    onDone: () => {
      if (action !== null) toasts.show({ id: 'member-moderated', tone: 'positive', message: texts[action.kind].done });
    },
  });

  let body: JSX.Element;
  if (query.isPending) {
    body = (
      <div role="status" aria-label="Loading members">
        <Stack gap="sm">
          {[0, 1, 2, 3, 4].map((row) => (
            <Skeleton key={row} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  } else if (query.isError && members.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the members.
      </Alert>
    );
  } else if (members.length === 0) {
    body = <Text tone="secondary">No members yet. Add someone to get started.</Text>;
  } else if (shown.length === 0) {
    body = <Text tone="secondary">No one called “{search.trim()}” is in this community.</Text>;
  } else {
    body = (
      <div role="list" aria-label="Members">
        {shown.map((member) => (
          <MemberRow
            key={member.id}
            member={member}
            rights={rights}
            onChangeRoles={setAssignee}
            onModerate={(kind, target) => {
              setAction({ kind, member: target });
              confirm.request();
            }}
          />
        ))}
      </div>
    );
  }

  return (
    <Stack gap="lg">
      <SectionHeading title="Members" description="Everyone in the community, with the roles they hold." />
      <TextField label="Search members" labelHidden type="search" startIcon="Search" placeholder="Search members" value={search} onChange={setSearch} />
      <Stack gap="sm" direction="row" wrap>
        {rights.add && (
          <Button variant="primary" startIcon={<Icon name="UserPlus" size="sm" />} onClick={() => setAdding(true)}>
            Add member
          </Button>
        )}
        <Text tone="secondary" as="p">
          {search.trim() === '' ? `${members.length} ${members.length === 1 ? 'member' : 'members'}` : `${shown.length} of ${members.length} members`}
        </Text>
      </Stack>
      {body}
      <AddMemberDialog communityId={communityId} members={members} open={adding} onClose={() => setAdding(false)} />
      {assignee !== null && (
        <RoleAssignmentDialog
          communityId={communityId}
          member={{ userId: assignee.userId, name: memberName(assignee) }}
          open
          onClose={() => setAssignee(null)}
        />
      )}
      {confirm.dialog}
    </Stack>
  );
}
