/**
 * Instance admin > Communities (#848 C4): every community with its member and channel counts, a search, a link into
 * the community and the admin force-delete (its name typed to confirm, as in the community's own settings).
 */
import { useState, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import {
  Avatar,
  IconButton,
  ListRow,
  Stack,
  Table,
  Text,
  TextField,
  useConfirmDestructive,
  useToasts,
  useWidthRange,
  type TableRow,
} from '../../../../kit';
import type { CommunityStatsDto } from '../../../../api-client/types.gen';
import { useAdminCommunities, useForceRemoveCommunity } from '../../../../data/adminCommunities';
import type { AdminCommunitiesRights } from '../../../../data/instanceAdmin';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { AdminHeading, EmptyLine, LoadError, LoadingRows, NoAccess } from './parts';

const dateLabel = (value: string): string => new Date(value).toLocaleDateString();

function CommunityAvatar({ community }: { community: CommunityStatsDto }): JSX.Element {
  const { blobUrl } = useAuthenticatedImage(community.avatar);
  return <Avatar decorative shape="rounded" name={community.name} src={blobUrl ?? undefined} size="sm" />;
}

export function CommunitiesSection({ rights, onBack }: { rights: AdminCommunitiesRights; onBack: () => void }): JSX.Element {
  const navigate = useNavigate();
  const [search, setSearch] = useState('');
  const [target, setTarget] = useState<CommunityStatsDto | null>(null);
  const { communities, query } = useAdminCommunities(search, rights.read);
  const { remove } = useForceRemoveCommunity();
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const asRows = useWidthRange() !== 'wide';

  const confirm = useConfirmDestructive({
    title: target ? `Delete ${target.name}?` : 'Delete this community?',
    description: 'Every channel, message and membership goes with it. This cannot be undone.',
    confirmLabel: 'Delete community',
    phrase: { phrase: target?.name ?? '', label: 'Community name' },
    run: async () => {
      if (target !== null) await remove(target.id);
    },
    errorMessage: (error) => {
      logger.error('Failed to delete a community:', error);
      return getErrorMessage(error, "Couldn't delete the community. Try again.");
    },
    onDone: () => {
      if (target !== null) toasts.show({ id: 'admin-community-deleted', tone: 'positive', message: `Deleted ${target.name}` });
      setTarget(null);
    },
  });

  if (!rights.read) return <NoAccess title="Communities" onBack={onBack} />;

  const askDelete = (community: CommunityStatsDto) => {
    setTarget(community);
    confirm.request();
  };

  const actions = (community: CommunityStatsDto) => (
    <>
      <IconButton
        icon="ExternalLink"
        label={`Open ${community.name}`}
        size={phone ? 'md' : 'sm'}
        onClick={() => navigate(`/community/${community.id}`)}
      />
      {rights.remove && (
        <IconButton
          icon="Trash2"
          label={`Delete ${community.name}`}
          size={phone ? 'md' : 'sm'}
          onClick={() => askDelete(community)}
        />
      )}
    </>
  );

  let body: JSX.Element;
  if (query.isPending) {
    body = <LoadingRows label="Loading communities" rows={5} />;
  } else if (query.isError && communities.length === 0) {
    body = <LoadError title="Communities" onRetry={() => void query.refetch()} />;
  } else if (communities.length === 0) {
    body = (
      <EmptyLine>
        {search.trim() === '' ? 'This instance has no communities yet.' : `No community called “${search.trim()}” exists.`}
      </EmptyLine>
    );
  } else if (asRows) {
    body = (
      <div role="list" aria-label="Communities">
        {communities.map((community) => (
          <div role="listitem" key={community.id}>
            <ListRow
              size="lg"
              primary={community.name}
              secondary={`${community.memberCount.toLocaleString()} members · ${community.channelCount.toLocaleString()} channels · Created ${dateLabel(community.createdAt)}`}
              leading={<CommunityAvatar community={community} />}
              trailing={actions(community)}
            />
          </div>
        ))}
      </div>
    );
  } else {
    const rows: TableRow[] = communities.map((community) => ({
      id: community.id,
      cells: {
        community: (
          <Stack gap="sm" direction="row">
            <CommunityAvatar community={community} />
            <Stack gap="xs">
              <Text variant="name" truncate>
                {community.name}
              </Text>
              {community.description && (
                <Text variant="small" tone="secondary" truncate>
                  {community.description}
                </Text>
              )}
            </Stack>
          </Stack>
        ),
        members: community.memberCount.toLocaleString(),
        channels: community.channelCount.toLocaleString(),
        created: dateLabel(community.createdAt),
        actions: <Stack gap="xs" direction="row">{actions(community)}</Stack>,
      },
    }));
    body = (
      <Table
        label="Communities"
        columns={[
          { id: 'community', header: 'Community' },
          { id: 'members', header: 'Members', align: 'end' },
          { id: 'channels', header: 'Channels', align: 'end' },
          { id: 'created', header: 'Created' },
          { id: 'actions', header: 'Actions', align: 'end' },
        ]}
        rows={rows}
      />
    );
  }

  return (
    <Stack gap="lg">
      <AdminHeading title="Communities" description="Every community on the instance." />
      <TextField
        label="Search communities"
        labelHidden
        type="search"
        startIcon="Search"
        placeholder="Search communities"
        value={search}
        onChange={setSearch}
      />
      {body}
      {confirm.dialog}
    </Stack>
  );
}
