/**
 * A conversation's right content (C4 I2b): the other person (a 1:1) or the group's members. The 1:1 card reuses
 * the members island's pieces — the kit `Avatar` with `personColour` and the authenticated picture — and opens the
 * same profile the channel's rows do (`UserProfileContext`). A group lists its members, with presence, as a keyboard
 * list; the reader's own row says so. A phone gets the same content in a Sheet (the template), and at wide it is the
 * right island.
 *
 * The group query is the old DM screen's (`useDmGroup`: the conversation's, with the list's entry standing in until
 * it lands). A group that cannot be read (403/404) shows the failure, never a made-up list.
 */
import { useCallback, useContext, useMemo, type JSX } from 'react';
import { Avatar, Button, ListRow, Skeleton, Stack, Text, personColour, useListFocus, type RowFocus } from '../../../kit';
import { useBulkPresence } from '../../../data/members';
import { useCurrentUser } from '../../../hooks/useCurrentUser';
import { useDmGroup } from '../../../hooks/useDmGroup';
import { useAuthenticatedImage } from '../../../hooks/useAuthenticatedImage';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { getDmOtherUser } from '../../../utils/dmHelpers';
import { getHttpStatus } from '../../../utils/httpError';
import type { LoungeScreenProps } from '../screen';

const personName = (user: { username: string; displayName?: string | null }) => user.displayName || user.username;

function IslandSkeleton(): JSX.Element {
  return (
    <Stack gap="sm">
      {Array.from({ length: 4 }, (_, i) => (
        <Stack key={i} direction="row" gap="sm">
          <Skeleton shape="circle" size="md" />
          <Stack gap="xs" fill>
            <Skeleton shape="text" lines={2} />
          </Stack>
        </Stack>
      ))}
    </Stack>
  );
}

function Failure({ status }: { status: number | null }): JSX.Element {
  return (
    <Stack gap="xs" align="start">
      <Text variant="title" as="h2">
        {status === 404 ? 'Conversation not found' : status === 403 ? "You don't have access to this conversation" : "Couldn't load this conversation"}
      </Text>
      <Text variant="meta" tone="secondary" as="p">
        {status === 404
          ? 'It may have been deleted, or the link is wrong.'
          : status === 403
            ? "You're not a member of this conversation."
            : 'Try opening it again from your inbox.'}
      </Text>
    </Stack>
  );
}

export function DmMembersIsland({ params }: LoungeScreenProps): JSX.Element {
  const dmGroupId = params.dmGroupId ?? '';
  const { data: group, isPending, error } = useDmGroup(dmGroupId);
  const { user } = useCurrentUser();
  const me = user?.id;
  const presence = useBulkPresence(group !== undefined);
  const onlineMap = presence.data?.presence;
  const profile = useContext(UserProfileContext);
  const openProfile = profile?.openProfile;
  const onOpenProfile = useCallback((id: string) => openProfile?.(id), [openProfile]);
  const other = getDmOtherUser(group, me);

  // A cached group still stands when a refetch fails for another reason; only 403/404 (and no cache) is the failure.
  if (group === undefined) {
    if (isPending || error === null) return <IslandSkeleton />;
    return <Failure status={getHttpStatus(error) ?? null} />;
  }

  if (!group.isGroup && other !== undefined) {
    return (
      <OtherPersonCard
        id={other.id}
        name={personName(other)}
        username={other.username}
        avatarFileId={other.avatarUrl ?? null}
        online={onlineMap?.[other.id] === true}
        {...(openProfile ? { onOpenProfile } : {})}
      />
    );
  }

  return (
    <GroupMemberList
      members={(group.members ?? []).map((member) => member.user)}
      me={me}
      online={onlineMap}
      {...(openProfile ? { onOpenProfile } : {})}
    />
  );
}

interface Person {
  id: string;
  username: string;
  displayName?: string | null;
  avatarUrl?: string | null;
}

interface OtherPersonCardProps {
  id: string;
  name: string;
  username: string;
  avatarFileId: string | null;
  online: boolean;
  onOpenProfile?: (id: string) => void;
}

/** The 1:1's other person: their picture, name, handle and presence, and the way to their profile. */
function OtherPersonCard({ id, name, username, avatarFileId, online, onOpenProfile }: OtherPersonCardProps): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(avatarFileId);
  return (
    <Stack gap="lg">
      <Stack gap="xs">
        <Text variant="title" as="h2">
          {name}
        </Text>
        <Text variant="meta" tone="secondary">
          @{username}
        </Text>
      </Stack>
      <Stack gap="sm" align="start">
        <Avatar name={name} src={blobUrl ?? undefined} colour={personColour(id)} size="xl" presence={online ? 'online' : 'offline'} />
        <Text variant="body" as="p">
          {online ? 'Online' : 'Offline'}
        </Text>
        {onOpenProfile !== undefined && (
          <Button variant="soft" onClick={() => onOpenProfile(id)}>
            View profile
          </Button>
        )}
      </Stack>
    </Stack>
  );
}

function GroupMemberList({
  members,
  me,
  online,
  onOpenProfile,
}: {
  members: readonly Person[];
  me: string | undefined;
  online: Readonly<Record<string, boolean>> | undefined;
  onOpenProfile?: (id: string) => void;
}): JSX.Element {
  const rows = useMemo(
    () => members.map((member) => ({ id: member.id, label: personName(member), disabled: false })),
    [members],
  );
  const list = useListFocus({ rows, selected: null });
  return (
    <Stack gap="lg">
      <Stack gap="xs">
        <Text variant="title" as="h2">
          Members
        </Text>
        <Text variant="meta" tone="secondary">
          {members.length === 1 ? '1 member' : `${members.length} members`}
        </Text>
      </Stack>
      <div {...list.listProps}>
        <Stack gap="xs">
          {members.map((member) => (
            <MemberRow key={member.id} member={member} me={me} online={online?.[member.id] === true} focus={list.rowFocus(member.id)} onOpen={onOpenProfile} />
          ))}
        </Stack>
      </div>
    </Stack>
  );
}

interface MemberRowProps {
  member: Person;
  me: string | undefined;
  online: boolean;
  focus: RowFocus;
  onOpen?: (id: string) => void;
}

function MemberRow({ member, me, online, focus, onOpen }: MemberRowProps): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(member.avatarUrl ?? null);
  const name = personName(member);
  return (
    <ListRow
      size="lg"
      primary={member.id === me ? `${name} (you)` : name}
      secondary={`@${member.username}`}
      muted={!online}
      leading={<Avatar decorative name={name} src={blobUrl ?? undefined} colour={personColour(member.id)} presence={online ? 'online' : 'offline'} />}
      onClick={onOpen ? () => onOpen(member.id) : undefined}
      focus={focus}
    />
  );
}
