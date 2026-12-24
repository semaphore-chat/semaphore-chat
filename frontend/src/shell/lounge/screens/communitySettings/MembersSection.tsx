/**
 * Community settings > Members (#848 C4, U3b): everyone in the community, searched by name or username, each row with
 * their picture, handle and role tags, and a More menu for what the user's actions allow: change roles
 * (`UPDATE_MEMBER`), remove (`DELETE_MEMBER`, asked with the kit's confirm), and kick, time out and ban as the server
 * would allow on that person (`pieces/moderation`, the same actions and dialogs as the member list). Add member (`CREATE_MEMBER`) lists the instance's accounts not in the community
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
import { useMemberModeration, useModerationRank, type ModerationOptions } from '../../../../data/memberModeration';
import { moderationEntries } from '../../pieces/moderation/moderationEntries';
import { CloseOnRouteChange } from '../../pieces/moderation/CloseOnRouteChange';
import { ModerationHost } from '../../pieces/moderation/ModerationHost';
import { useModerationRequest, type ModerationKind } from '../../pieces/moderation/moderationRequest';
import { useCommunityTimeouts } from '../../../../data/communityModeration';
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

/** Add someone the community does not have yet (`CREATE_MEMBER`), found by name or username. */
function AddMemberDialog({ communityId, members, open, onClose }: AddMemberDialogProps): JSX.Element {
  const [search, setSearch] = useState('');
  const [failure, setFailure] = useState<string | null>(null);
  const memberUserIds = useMemo(() => new Set(members.map((member) => member.userId)), [members]);
  const { people, status, retry } = useAddableUsers(communityId, memberUserIds, search, { enabled: open });
  const { add, adding } = useMemberAdmin(communityId);
  const toasts = useToasts();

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
      <div role="status" aria-label="Searching">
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
        Couldn&apos;t search for people.
      </Alert>
    );
  } else if (people.length === 0) {
    body = (
      <Text tone="secondary" as="p">
        {search.trim() === '' ? 'Search by name or username to find people to add.' : `No one called “${search.trim()}” to add. People already here aren’t listed.`}
      </Text>
    );
  } else {
    body = (
      <div role="list" aria-label="People to add">
        {people.map((person) => (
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
      top={<TextField label="Search people" labelHidden type="search" startIcon="Search" placeholder="Search people" value={search} onChange={setSearch} />}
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
  communityId: string;
  member: MembershipResponseDto;
  rights: MemberAdminRights;
  /** What the rank rule lets the reader do to this member. */
  allowed: ModerationOptions;
  timedOut: boolean;
  onChangeRoles(member: MembershipResponseDto): void;
  onRemove(member: MembershipResponseDto): void;
}

function MemberRow({ communityId, member, rights, allowed, timedOut, onChangeRoles, onRemove }: MemberRowProps): JSX.Element {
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
  const moderate = useModerationRequest();
  const moderation = useMemberModeration(communityId, member.userId, open);
  const actions = moderationEntries(moderation, (kind: ModerationKind) => moderate?.({ kind, communityId, userId: member.userId, name }));
  const mayModerate = allowed.kick || allowed.timeout || allowed.ban || (allowed.removeTimeout && timedOut);
  // "Remove from community" is another permission than Kick on the server: offered only where Kick is not.
  const removable = rights.remove && allowed.outranks && !allowed.kick;
  const items: MenuEntry[] = [
    ...(rights.update ? [{ id: 'roles', label: 'Change roles', icon: 'Shield' as const, onSelect: () => onChangeRoles(member) }] : []),
    ...(removable ? [{ id: 'remove', label: 'Remove from community', icon: 'X' as const, onSelect: () => onRemove(member) }] : []),
    ...((rights.update || removable) && mayModerate && actions.length > 0 ? [{ id: 'divide', divider: true as const }] : []),
    ...(mayModerate ? actions : []),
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
            {(items.length > 0 || mayModerate) && (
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
      {open && <CloseOnRouteChange onChange={() => setOpen(false)} />}
      <Menu
        open={open}
        anchor={anchor}
        onClose={() => setOpen(false)}
        label={`More for ${name}`}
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
    </div>
  );
}

function MembersList({ communityId, rights }: { communityId: string; rights: MemberAdminRights }): JSX.Element {
  const { members, query } = useCommunityMembers(communityId);
  const { remove } = useMemberAdmin(communityId);
  const toasts = useToasts();
  const rank = useModerationRank(communityId);
  const rankOf = (member: MembershipResponseDto) => rank({ userId: member.userId, roles: member.roles, instanceRole: member.user?.role });
  // Who is timed out decides whether a row you don't outrank has anything to offer.
  const { timeouts } = useCommunityTimeouts(communityId, { enabled: members.some((member) => rankOf(member).removeTimeout) });
  const timedOut = new Set(timeouts.map((timeout) => timeout.userId));
  const [search, setSearch] = useState('');
  const [adding, setAdding] = useState(false);
  const [assignee, setAssignee] = useState<MembershipResponseDto | null>(null);
  const [removing, setRemoving] = useState<MembershipResponseDto | null>(null);
  const shown = members.filter((member) => memberMatches(member, search));
  const name = removing ? memberName(removing) : 'them';
  const confirm = useConfirmDestructive({
    title: `Remove ${name}?`,
    description: 'They lose their roles and leave the community. They can join again with an invite.',
    confirmLabel: 'Remove member',
    run: async () => {
      if (removing !== null) await remove(removing.userId);
    },
    errorMessage: (error) => {
      logger.error('Failed to remove a member:', error);
      return getErrorMessage(error, "Couldn't finish that. Try again.");
    },
    onDone: () => {
      if (removing !== null) toasts.show({ id: 'member-moderated', tone: 'positive', message: `Removed ${name}` });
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
            communityId={communityId}
            member={member}
            rights={rights}
            allowed={rankOf(member)}
            timedOut={timedOut.has(member.userId)}
            onChangeRoles={setAssignee}
            onRemove={(target) => {
              setRemoving(target);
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

export function MembersSection(props: { communityId: string; rights: MemberAdminRights }): JSX.Element {
  return (
    <ModerationHost>
      {/* Another community starts afresh: a menu or a confirm asked in one must not act in the next. */}
      <MembersList key={props.communityId} {...props} />
    </ModerationHost>
  );
}
