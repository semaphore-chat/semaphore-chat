/**
 * Community settings > Private channels (#848 C4 U3a part 2): pick a private channel, see who is in it, take someone
 * off it (`DELETE_MEMBER`, asks first) and add people (`CREATE_MEMBER`: a Sheet that searches the community's members
 * not in it yet, pick several, Add). Everything acts at once.
 */
import { useMemo, useState, type JSX } from 'react';
import {
  Alert,
  Avatar,
  Button,
  Checkbox,
  Icon,
  IconButton,
  ListRow,
  SelectField,
  Sheet,
  Skeleton,
  Stack,
  Text,
  TextField,
  personColour,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
} from '../../../../kit';
import { useCommunityChannels } from '../../../../data/channels';
import {
  useAddableMembers,
  useChannelMemberChanges,
  usePrivateChannelMembers,
  type ChannelAdminRights,
  type ChannelPerson,
} from '../../../../data/channelAdmin';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import type { Channel } from '../../../../types/channel.type';
import { logger } from '../../../../utils/logger';
import { getErrorMessage } from '../../../../utils/format';
import { SectionHeading } from '../settings/parts';
import { channelLabel } from './ChannelsSection';

function PersonAvatar({ person }: { person: ChannelPerson }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(person.avatarFileId);
  return <Avatar decorative name={person.name} src={blobUrl ?? undefined} colour={personColour(person.userId)} size="sm" />;
}

const secondaryOf = (person: ChannelPerson) => (person.username && person.username !== person.name ? `@${person.username}` : undefined);

function AddMembersSheet({
  communityId,
  channel,
  members,
  open,
  onClose,
}: {
  communityId: string;
  channel: Channel;
  members: readonly ChannelPerson[];
  open: boolean;
  onClose(): void;
}): JSX.Element {
  const [search, setSearch] = useState('');
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [adding, setAdding] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const { people, status, refetch } = useAddableMembers(communityId, members, search, { enabled: open });
  const { add } = useChannelMemberChanges();
  const toasts = useToasts();

  const close = () => {
    if (adding) return;
    onClose();
    setSearch('');
    setPicked(new Set());
    setFailure(null);
  };
  const toggle = (userId: string) =>
    setPicked((was) => {
      const next = new Set(was);
      if (next.has(userId)) next.delete(userId);
      else next.add(userId);
      return next;
    });
  const submit = async () => {
    setAdding(true);
    setFailure(null);
    const failed = new Set<string>();
    for (const userId of picked) {
      try {
        await add(channel.id, userId);
      } catch (error) {
        logger.error('Failed to add a channel member:', error);
        failed.add(userId);
      }
    }
    setAdding(false);
    const added = picked.size - failed.size;
    if (failed.size > 0) {
      // The ones that failed stay picked for a retry.
      setPicked(failed);
      setFailure(failed.size === 1 ? "Couldn't add 1 person. Try again." : `Couldn't add ${failed.size} people. Try again.`);
      return;
    }
    toasts.show({ id: 'channel-members-added', tone: 'positive', message: added === 1 ? `Added 1 person to ${channelLabel(channel)}` : `Added ${added} people to ${channelLabel(channel)}` });
    close();
  };

  let body: JSX.Element;
  if (status === 'pending') {
    body = (
      <div role="status" aria-label="Loading members">
        <Stack gap="xs">
          {[0, 1, 2, 3].map((row) => (
            <Skeleton key={row} shape="rect" height="lg" />
          ))}
        </Stack>
      </div>
    );
  } else if (status === 'error') {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: refetch }}>
        Couldn&apos;t load the community&apos;s members.
      </Alert>
    );
  } else if (people.length === 0) {
    body = (
      <Text tone="secondary" as="p">
        {search.trim() === '' ? 'Everyone in the community is in this channel already.' : `No one called “${search.trim()}” who isn't in it yet.`}
      </Text>
    );
  } else {
    body = (
      <div role="list" aria-label="Community members">
        {people.map((person) => (
          <div role="listitem" key={person.userId}>
            <ListRow
              size="lg"
              primary={person.name}
              secondary={secondaryOf(person)}
              leading={<PersonAvatar person={person} />}
              trailing={<Checkbox checked={picked.has(person.userId)} onChange={() => toggle(person.userId)} label={`Select ${person.name}`} labelHidden disabled={adding} />}
              trailingLabel={picked.has(person.userId) ? 'selected' : undefined}
              disabled={adding}
              onClick={() => toggle(person.userId)}
            />
          </div>
        ))}
      </div>
    );
  }

  return (
    <Sheet
      open={open}
      onClose={close}
      title={`Add members to ${channelLabel(channel)}`}
      top={<TextField label="Search members" labelHidden type="search" startIcon="Search" placeholder="Search members" value={search} onChange={setSearch} />}
      actions={
        <>
          <Button variant="ghost" onClick={close} disabled={adding}>
            Cancel
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={adding} disabled={picked.size === 0}>
            {picked.size > 1 ? `Add ${picked.size} members` : 'Add'}
          </Button>
        </>
      }
    >
      <Stack gap="md">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        {body}
      </Stack>
    </Sheet>
  );
}

export function PrivateChannelsSection({ communityId, rights }: { communityId: string; rights: ChannelAdminRights }): JSX.Element {
  const { text, voice, query } = useCommunityChannels(communityId);
  const privates = useMemo(() => [...text, ...voice].filter((channel) => channel.isPrivate), [text, voice]);
  const [chosenId, setChosenId] = useState<string | null>(null);
  // The chosen channel, or the first when none is chosen or it went (deleted, made public).
  const channel = privates.find((entry) => entry.id === chosenId) ?? privates[0] ?? null;
  const { members, query: membersQuery } = usePrivateChannelMembers(channel?.id ?? null);
  const { remove } = useChannelMemberChanges();
  const phone = useWidthRange() === 'phone';
  const [adding, setAdding] = useState(false);
  const [target, setTarget] = useState<ChannelPerson | null>(null);
  const confirm = useConfirmDestructive({
    title: `Remove ${target?.name ?? 'them'} from ${channel ? channelLabel(channel) : 'the channel'}?`,
    description: "They won't see the channel any more. You can add them again.",
    confirmLabel: 'Remove',
    run: async () => {
      if (target !== null && channel !== null) await remove(channel.id, target.userId);
    },
    errorMessage: (error) => getErrorMessage(error, "Couldn't remove them. Try again."),
  });

  let body: JSX.Element;
  if (query.isPending) {
    body = (
      <div role="status" aria-label="Loading private channels">
        <Skeleton shape="text" lines={3} />
      </div>
    );
  } else if (query.isError && privates.length === 0) {
    body = (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load the channels.
      </Alert>
    );
  } else if (channel === null) {
    body = (
      <Text tone="secondary" as="p">
        No private channels yet. Make a channel private to choose who can see it.
      </Text>
    );
  } else {
    let list: JSX.Element;
    if (membersQuery.isPending) {
      list = (
        <div role="status" aria-label="Loading the channel's members">
          <Stack gap="xs">
            {[0, 1, 2].map((row) => (
              <Skeleton key={row} shape="rect" height="lg" />
            ))}
          </Stack>
        </div>
      );
    } else if (membersQuery.isError && members.length === 0) {
      list = (
        <Alert severity="danger" action={{ label: 'Try again', onClick: () => void membersQuery.refetch() }}>
          Couldn&apos;t load the channel&apos;s members.
        </Alert>
      );
    } else if (members.length === 0) {
      list = (
        <Text tone="secondary" as="p">
          No one is in this channel yet.
        </Text>
      );
    } else {
      list = (
        <div role="list" aria-label={`Members of ${channelLabel(channel)}`}>
          {members.map((person) => (
            <div role="listitem" key={person.userId}>
              <ListRow
                size="lg"
                primary={person.name}
                secondary={secondaryOf(person)}
                leading={<PersonAvatar person={person} />}
                trailing={
                  rights.removeMember ? (
                    <IconButton
                      icon="X"
                      label={`Remove ${person.name}`}
                      size={phone ? 'md' : 'sm'}
                      onClick={() => {
                        setTarget(person);
                        confirm.request();
                      }}
                    />
                  ) : undefined
                }
              />
            </div>
          ))}
        </div>
      );
    }
    body = (
      <Stack gap="lg">
        <SelectField
          label="Private channel"
          value={channel.id}
          onChange={setChosenId}
          options={privates.map((entry) => ({ value: entry.id, label: channelLabel(entry) }))}
        />
        {membersQuery.isSuccess && (
          <Text variant="section" tone="secondary" as="h3">
            {members.length === 1 ? '1 member' : `${members.length} members`}
          </Text>
        )}
        {rights.addMember && (
          <Stack gap="sm" direction="row" wrap>
            <Button variant="primary" startIcon={<Icon name="UserPlus" size="sm" />} onClick={() => setAdding(true)}>
              Add members
            </Button>
          </Stack>
        )}
        {list}
        {rights.addMember && <AddMembersSheet key={channel.id} communityId={communityId} channel={channel} members={members} open={adding} onClose={() => setAdding(false)} />}
      </Stack>
    );
  }

  return (
    <Stack gap="lg">
      <SectionHeading title="Private channels" description="Choose who can see each private channel." />
      {body}
      {confirm.dialog}
    </Stack>
  );
}
