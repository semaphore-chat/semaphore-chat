/**
 * Community settings > Mention groups (#848 C4, M2): `@group` mentions with their member counts, Create group,
 * Edit (the name, a search over the community's members and who is picked) and Delete behind a confirm. Creating and
 * editing share one sheet; editing reads the group's current members first. The name rules are the server's: letters,
 * numbers, hyphens and underscores, 50 characters at most.
 */
import { useEffect, useState, type JSX } from 'react';
import {
  Alert,
  Button,
  Checkbox,
  Icon,
  IconButton,
  ListRow,
  Sheet,
  Skeleton,
  Stack,
  Text,
  TextField,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
} from '../../../../kit';
import {
  GROUP_NAME_MAX,
  groupNameError,
  groupSaveMessage,
  useCommunityMentionGroups,
  useMentionGroupAdmin,
  useMentionGroupDetails,
  type MentionGroupRights,
} from '../../../../data/communityMentionGroups';
import { memberMatches, memberName, useCommunityMembers } from '../../../../data/communityPeople';
import type { AliasGroupSummaryDto } from '../../../../api-client/types.gen';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { SectionHeading } from '../settings/parts';

function GroupEditor({
  communityId,
  group,
  rights,
  onClose,
}: {
  communityId: string;
  group: AliasGroupSummaryDto | null;
  rights: MentionGroupRights;
  onClose(): void;
}): JSX.Element {
  const { members, query: membersQuery } = useCommunityMembers(communityId);
  const { group: details, query: detailsQuery } = useMentionGroupDetails(group?.id ?? null, { enabled: group !== null });
  const { create, rename, setMembers, creating, saving } = useMentionGroupAdmin(communityId);
  const toasts = useToasts();
  const [name, setName] = useState(group?.name ?? '');
  const [search, setSearch] = useState('');
  const [selected, setSelected] = useState<ReadonlySet<string> | null>(group === null ? new Set() : null);
  const [failure, setFailure] = useState<string | null>(null);
  const [tried, setTried] = useState(false);
  const working = creating || saving;
  // Creating takes the name with the group itself; editing renames and changes members under separate permissions
  // (`UPDATE_ALIAS_GROUP` and `UPDATE_ALIAS_GROUP_MEMBER`).
  const canRename = group === null || rights.update;
  const canEditMembers = group === null || rights.updateMembers;

  useEffect(() => {
    if (group !== null && details !== null) {
      setSelected(new Set(details.members.map((member) => member.id)));
    }
  }, [group, details]);

  const nameProblem = canRename ? (tried ? groupNameError(name) : name === '' ? null : groupNameError(name)) : null;
  const shown = members.filter((member) => memberMatches(member, search));
  const picked = selected ?? new Set<string>();

  const toggle = (userId: string, on: boolean) =>
    setSelected((was) => {
      const next = new Set(was ?? []);
      if (on) next.add(userId);
      else next.delete(userId);
      return next;
    });
  const allShownPicked = shown.length > 0 && shown.every((member) => picked.has(member.userId));
  const toggleAll = () =>
    setSelected((was) => {
      const next = new Set(was ?? []);
      for (const member of shown) {
        if (allShownPicked) next.delete(member.userId);
        else next.add(member.userId);
      }
      return next;
    });

  const close = () => {
    if (working) return;
    onClose();
  };
  const submit = async () => {
    setTried(true);
    const problem = canRename ? groupNameError(name) : null;
    if (problem !== null) {
      setFailure(problem);
      return;
    }
    if (selected === null) return;
    setFailure(null);
    try {
      if (group !== null) {
        // Only what the user may change and actually changed is sent: a name PUT needs UPDATE_ALIAS_GROUP, a members
        // PUT needs UPDATE_ALIAS_GROUP_MEMBER.
        const renamed = rights.update && name.trim() !== group.name;
        const before = new Set(details?.members.map((member) => member.id) ?? []);
        const membersChanged =
          rights.updateMembers &&
          details !== null &&
          (selected.size !== before.size || [...selected].some((id) => !before.has(id)));
        if (renamed) await rename(group.id, name);
        if (membersChanged) await setMembers(group.id, [...selected]);
        if (renamed || membersChanged) {
          toasts.show({ id: 'group-saved', tone: 'positive', message: `Saved @${name.trim()}` });
        }
      } else {
        await create(name, [...selected]);
        toasts.show({ id: 'group-created', tone: 'positive', message: `Created @${name.trim()}` });
      }
      onClose();
    } catch (error) {
      logger.error('Failed to save a mention group:', error);
      setFailure(groupSaveMessage(error));
    }
  };

  let people: JSX.Element;
  if (membersQuery.isPending || (group !== null && detailsQuery.isPending)) {
    people = (
      <div role="status" aria-label="Loading the group's members">
        <Stack gap="xs">
          {[0, 1, 2].map((row) => (
            <Skeleton key={row} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  } else if (membersQuery.isError) {
    people = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void membersQuery.refetch() }}>
        Couldn&apos;t load the community&apos;s members.
      </Alert>
    );
  } else if (group !== null && detailsQuery.isError) {
    people = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void detailsQuery.refetch() }}>
        Couldn&apos;t load this group&apos;s members.
      </Alert>
    );
  } else if (shown.length === 0) {
    people = (
      <Text tone="secondary" as="p">
        {search.trim() === '' ? 'No members in this community yet.' : `No one called “${search.trim()}”.`}
      </Text>
    );
  } else {
    people = (
      <div role="group" aria-label="Members of the group">
        {shown.map((member) => (
          <Checkbox
            key={member.id}
            label={memberName(member)}
            description={member.user ? `@${member.user.username}` : undefined}
            checked={picked.has(member.userId)}
            onChange={(on) => toggle(member.userId, on)}
            disabled={working || selected === null || !canEditMembers}
          />
        ))}
      </div>
    );
  }

  return (
    <Sheet
      open
      onClose={close}
      title={group === null ? 'Create mention group' : `Edit @${group.name}`}
      size="lg"
      top={
        <TextField
          label="Group name"
          value={name}
          onChange={setName}
          placeholder="designers"
          helper={`Mention it with @name. Letters, numbers, hyphens and underscores, ${GROUP_NAME_MAX} characters at most.`}
          error={nameProblem ?? undefined}
          maxLength={GROUP_NAME_MAX}
          disabled={working || !canRename}
        />
      }
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={working}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={working} disabled={selected === null}>
            {group === null ? 'Create group' : 'Save changes'}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        <Stack gap="sm">
          <TextField
            label="Search members"
            labelHidden
            type="search"
            startIcon="Search"
            placeholder="Search members"
            value={search}
            onChange={setSearch}
            disabled={working}
          />
          <Stack gap="sm" direction="row" wrap>
            <Button
              variant="soft"
              size="sm"
              onClick={toggleAll}
              disabled={working || shown.length === 0 || !canEditMembers}
            >
              {allShownPicked ? 'Deselect all' : 'Select all'}
            </Button>
            <Text tone="secondary" as="p">
              {picked.size} {picked.size === 1 ? 'member' : 'members'} picked
            </Text>
          </Stack>
        </Stack>
        {people}
      </Stack>
    </Sheet>
  );
}

export function MentionGroupsSection({ communityId, rights }: { communityId: string; rights: MentionGroupRights }): JSX.Element {
  const { groups, query } = useCommunityMentionGroups(communityId, { enabled: rights.read });
  const { remove } = useMentionGroupAdmin(communityId);
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const [editor, setEditor] = useState<{ group: AliasGroupSummaryDto | null } | null>(null);
  const [target, setTarget] = useState<AliasGroupSummaryDto | null>(null);
  const confirm = useConfirmDestructive({
    title: `Delete @${target?.name ?? 'this group'}?`,
    description: 'The group can no longer be mentioned. This cannot be undone.',
    confirmLabel: 'Delete group',
    run: async () => {
      if (target !== null) await remove(target.id);
    },
    errorMessage: (error) => {
      logger.error('Failed to delete a mention group:', error);
      return getErrorMessage(error, "Couldn't delete the group. Try again.");
    },
    onDone: () => toasts.show({ id: 'group-deleted', tone: 'positive', message: `Deleted @${target?.name ?? 'the group'}` }),
  });

  let body: JSX.Element;
  if (!rights.read) {
    body = <Alert severity="info">You don&apos;t have permission to see this community&apos;s mention groups.</Alert>;
  } else if (query.isPending) {
    body = (
      <div role="status" aria-label="Loading mention groups">
        <Stack gap="sm">
          {[0, 1, 2, 3].map((row) => (
            <Skeleton key={row} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  } else if (query.isError && groups.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the mention groups.
      </Alert>
    );
  } else if (groups.length === 0) {
    body = <Text tone="secondary">No mention groups yet. Make one to notify a team at once.</Text>;
  } else {
    body = (
      <div role="list" aria-label="Mention groups">
        {groups.map((group) => (
          <div role="listitem" key={group.id}>
            <ListRow
              size="lg"
              primary={`@${group.name}`}
              secondary={`${group.memberCount} ${group.memberCount === 1 ? 'member' : 'members'}`}
              leading={<Icon name="Users" size="md" tone="secondary" />}
              trailing={
                <>
                  {(rights.update || rights.updateMembers) && (
                    <IconButton
                      icon="Pencil"
                      label={`Edit @${group.name}`}
                      size={phone ? 'md' : 'sm'}
                      onClick={() => setEditor({ group })}
                    />
                  )}
                  {rights.remove && (
                    <IconButton
                      icon="Trash2"
                      label={`Delete @${group.name}`}
                      size={phone ? 'md' : 'sm'}
                      onClick={() => {
                        setTarget(group);
                        confirm.request();
                      }}
                    />
                  )}
                </>
              }
            />
          </div>
        ))}
      </div>
    );
  }

  return (
    <Stack gap="lg">
      <SectionHeading
        title="Mention groups"
        description="Mention @group to notify everyone in it at once."
      />
      <Stack gap="sm" direction="row" wrap>
        {rights.create && (
          <Button variant="primary" startIcon={<Icon name="Plus" size="sm" />} onClick={() => setEditor({ group: null })}>
            Create group
          </Button>
        )}
      </Stack>
      {body}
      {editor !== null && (
        <GroupEditor
          key={editor.group?.id ?? 'new'}
          communityId={communityId}
          group={editor.group}
          rights={rights}
          onClose={() => setEditor(null)}
        />
      )}
      {confirm.dialog}
    </Stack>
  );
}
