/**
 * A conversation's right content (C4 I2b): the other person (a 1:1) or the group's members. A 1:1 shows the other
 * person's profile itself (`ProfileView`, #848 C4 U2); a group's rows open the same profile Sheet the channel's rows
 * do (`UserProfileContext`). A group lists its members, with presence, as a keyboard
 * list; the reader's own row says so. A phone gets the same content in a Sheet (the template), and at wide it is the
 * right island.
 *
 * The group query is `useDmGroup` (the conversation's, with the list's entry standing in until
 * it lands). A group that cannot be read (403/404) shows the failure, never a made-up list.
 */
import { useCallback, useContext, useMemo, type JSX } from 'react';
import { Avatar, ListRow, Skeleton, Stack, Text, personColour, useListFocus, type RowFocus } from '../../../kit';
import { useBulkPresence } from '../../../data/members';
import { bulkPresenceOf, type PresencePayload, type UserPresence } from '../../../data/presence';
import { toPublicProfile, useProfile } from '../../../data/profile';
import { ProfileActions } from './profile/ProfileActions';
import { ProfileViewConnected } from './profile/ProfileView';
import { useCurrentUser } from '../../../hooks/useCurrentUser';
import { useDmGroup } from '../../../hooks/useDmGroup';
import { useAuthenticatedImage } from '../../../hooks/useAuthenticatedImage';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { getDmOtherUser } from '../../../utils/dmHelpers';
import { getHttpStatus } from '../../../utils/httpError';
import type { LoungeScreenProps } from '../screen';
import { EncryptionDetails } from './EncryptionDetails';
import type { PersonActionsTarget } from './moderation/PersonActions';
import { usePersonActions } from './moderation/usePersonActions';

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
      <Stack gap="lg">
        <OtherPersonProfile person={other} presence={bulkPresenceOf(presence.data, other.id)} />
        <EncryptionDetails chat={dmGroupId} other={other.id} me={me ?? ''} name={personName(other)} />
      </Stack>
    );
  }

  return (
    <GroupMemberList
      members={(group.members ?? []).map((member) => member.user)}
      me={me}
      presenceData={presence.data}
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

/**
 * The 1:1's other person: their profile, as the profile Sheet shows it (Discord's conversation profile panel), with
 * the friend button. The conversation's own member entry stands in until the full profile loads.
 */
function OtherPersonProfile({ person, presence }: { person: Person; presence: UserPresence }): JSX.Element {
  const load = useProfile(person.id);
  const profile = load.state === 'ready' ? load.profile : toPublicProfile(person);
  return (
    <ProfileViewConnected
      profile={profile}
      presence={presence}
      actions={<ProfileActions userId={person.id} own={false} inConversation />}
    />
  );
}

function GroupMemberList({
  members,
  me,
  presenceData,
  onOpenProfile,
}: {
  members: readonly Person[];
  me: string | undefined;
  presenceData: PresencePayload | undefined;
  onOpenProfile?: (id: string) => void;
}): JSX.Element {
  const rows = useMemo(
    () => members.map((member) => ({ id: member.id, label: personName(member), disabled: false })),
    [members],
  );
  const list = useListFocus({ rows, selected: null });
  // A group has no community: the row's actions are View profile and Message.
  const { ask, element } = usePersonActions();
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
            <MemberRow key={member.id} member={member} me={me} presence={bulkPresenceOf(presenceData, member.id)} focus={list.rowFocus(member.id)} onOpen={onOpenProfile} onActions={ask} />
          ))}
        </Stack>
      </div>
      {element}
    </Stack>
  );
}

interface MemberRowProps {
  member: Person;
  me: string | undefined;
  presence: UserPresence;
  focus: RowFocus;
  onOpen?: (id: string) => void;
  onActions(target: PersonActionsTarget): void;
}

function MemberRow({ member, me, presence, focus, onOpen, onActions }: MemberRowProps): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(member.avatarUrl ?? null);
  const name = personName(member);
  return (
    <ListRow
      size="lg"
      primary={member.id === me ? `${name} (you)` : name}
      secondary={`@${member.username}`}
      muted={presence === 'offline'}
      leading={<Avatar decorative name={name} src={blobUrl ?? undefined} colour={personColour(member.id)} presence={presence} />}
      onClick={onOpen ? () => onOpen(member.id) : undefined}
      onOpenActions={(request) => onActions({ userId: member.id, name, request, communityId: null })}
      focus={focus}
    />
  );
}
