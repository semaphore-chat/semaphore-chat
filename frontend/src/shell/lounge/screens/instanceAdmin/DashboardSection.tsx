/**
 * Instance admin > Dashboard (#848 C4): the "Needs attention" notice (the server's own signals: disk, users over
 * quota, an unreachable storage endpoint and LiveKit), then rounded totals that link to their pages, then storage and
 * server details. The classic dashboard's layout, in the kit.
 */
import { useNavigate } from 'react-router-dom';
import type { JSX } from 'react';
import { Alert, Button, CardGrid, Icon, Skeleton, Stack, Text, type IconName } from '../../../../kit';
import type { InstanceStorageStatsDto } from '../../../../api-client/types.gen';
import { formatFileSize } from '../../../../utils/format';
import { diskSeverity, getAttentionItems, type AttentionItem } from '../../../../data/adminAttention';
import {
  formatCount,
  formatUptime,
  useInstanceDashboard,
  type AdminDashboardRights,
  type InstanceAdminSectionId,
} from '../../../../data/instanceAdmin';
import { INSTANCE_ADMIN_INVITES_PATH, INSTANCE_ADMIN_STORAGE_PATH, INSTANCE_ADMIN_USERS_PATH } from '../../../loungeRoutes';
import { sectionById } from './sections';
import { AdminHeading, LoadError, NoAccess, StatTile, UsageBar, ValueRow } from './parts';

interface DashboardTile {
  label: string;
  value: number;
  icon: IconName;
  to?: string;
  section?: InstanceAdminSectionId;
}

export function DashboardSection({
  rights,
  sections,
  onBack,
}: {
  rights: AdminDashboardRights;
  /** Which pages this admin may open: a tile for another one names why it does not link. */
  sections: Record<InstanceAdminSectionId, boolean>;
  onBack: () => void;
}): JSX.Element {
  const navigate = useNavigate();
  const { stats, statsQuery, storage, storageQuery, livekit } = useInstanceDashboard(rights.read);
  if (!rights.read) return <NoAccess title="Dashboard" onBack={onBack} />;
  if (statsQuery.isError && !stats) return <LoadError title="Dashboard" onRetry={() => void statsQuery.refetch()} />;

  const items = getAttentionItems({ storage, storageError: storageQuery.isError, livekit });
  const tiles: DashboardTile[] = stats
    ? [
        { label: 'Users', value: stats.totalUsers, icon: 'Users' as const, to: INSTANCE_ADMIN_USERS_PATH, section: 'users' as const },
        { label: 'Communities', value: stats.totalCommunities, icon: 'LayoutGrid' as const, to: '/admin/communities', section: 'communities' as const },
        { label: 'Channels', value: stats.totalChannels, icon: 'Hash' as const, to: '/admin/communities', section: 'communities' as const },
        { label: 'Messages', value: stats.totalMessages, icon: 'MessageSquare' as const },
        { label: 'Active invites', value: stats.activeInvites, icon: 'Link' as const, to: INSTANCE_ADMIN_INVITES_PATH, section: 'invites' as const },
        {
          label: 'Banned users',
          value: stats.bannedUsers,
          icon: 'Lock' as const,
          to: `${INSTANCE_ADMIN_USERS_PATH}?status=banned`,
          section: 'users' as const,
        },
      ]
    : [];

  return (
    <Stack gap="xl">
      <AdminHeading title="Dashboard" description="An overview of your instance." />

      <Stack gap="sm">
        <Text variant="section" as="h3">
          Needs attention
        </Text>
        {storageQuery.isPending ? (
          <Skeleton shape="rect" height="lg" />
        ) : items.length === 0 ? (
          <Stack gap="sm" direction="row">
            <Icon name="CircleCheck" tone="positive" size="sm" />
            <Text tone="secondary">All good: nothing needs attention.</Text>
          </Stack>
        ) : (
          <Stack gap="sm">
            {items.map((item) => (
              <AttentionAlert key={item.id} item={item} onRetry={() => void storageQuery.refetch()} navigate={navigate} />
            ))}
          </Stack>
        )}
      </Stack>

      <Stack gap="sm">
        <Text variant="section" as="h3">
          Totals
        </Text>
        <Stack gap="sm" direction="row" wrap>
          {statsQuery.isPending
            ? [0, 1, 2, 3, 4, 5].map((index) => (
                <Stack key={index} gap="xs" fill>
                  <Skeleton shape="rect" height="lg" />
                </Stack>
              ))
            : null}
        </Stack>
        {!statsQuery.isPending && (
          <CardGrid>
            {tiles.map((tile) => {
              const open = tile.section === undefined || sections[tile.section];
              return (
                <StatTile
                  key={tile.label}
                  label={tile.label}
                  value={tile.value}
                  display={formatCount(tile.value)}
                  icon={tile.icon}
                  onClick={tile.to === undefined || !open ? undefined : () => navigate(tile.to as string)}
                  lockedReason={
                    !open && tile.section !== undefined
                      ? `Your instance roles don't include access to ${sectionById(tile.section).name}.`
                      : undefined
                  }
                />
              );
            })}
          </CardGrid>
        )}
      </Stack>

      {!storageQuery.isError && (
        <Stack gap="sm">
          <Stack gap="md" direction="row" wrap>
            <Text variant="section" as="h3">
              Storage &amp; server
            </Text>
            <Button variant="text" size="sm" onClick={() => navigate(INSTANCE_ADMIN_STORAGE_PATH)}>
              View storage
            </Button>
          </Stack>
          {storage ? (
            <StoragePanel storage={storage} />
          ) : (
            <Skeleton shape="rect" height="lg" />
          )}
        </Stack>
      )}
    </Stack>
  );
}

function AttentionAlert({
  item,
  onRetry,
  navigate,
}: {
  item: AttentionItem;
  onRetry: () => void;
  navigate: (to: string) => void;
}): JSX.Element {
  const action =
    item.to !== undefined
      ? { label: item.actionLabel, onClick: () => navigate(item.to as string) }
      : item.href !== undefined
        ? { label: item.actionLabel, onClick: () => window.open(item.href, '_blank', 'noopener,noreferrer') }
        : { label: item.actionLabel, onClick: onRetry };
  return (
    <Alert severity={item.severity === 'error' ? 'danger' : 'warning'} title={item.title} action={action}>
      {item.detail}
    </Alert>
  );
}

function StoragePanel({ storage }: { storage: InstanceStorageStatsDto }): JSX.Element {
  const { server } = storage;
  const byType = storage.storageByType.map((item) => item.type.replace(/_/g, ' ').toLowerCase());
  return (
    <Stack gap="md">
      <Stack gap="sm">
        {server.diskTotalBytes > 0 && (
          <UsageBar
            label="Server disk"
            used={server.diskUsedBytes}
            total={server.diskTotalBytes}
            percent={server.diskUsedPercent}
            tone={diskSeverity(server.diskUsedPercent) === 'error' ? 'danger' : 'accent'}
            formatSize={formatFileSize}
          />
        )}
        <UsageBar
          label="Server memory"
          used={server.memoryUsedBytes}
          total={server.memoryTotalBytes}
          percent={server.memoryUsedPercent}
          tone="accent"
          formatSize={formatFileSize}
        />
        <ValueRow label="CPU">{server.cpuCores} cores</ValueRow>
        <ValueRow label="Load average">{server.loadAverage.map((value) => value.toFixed(2)).join(', ')}</ValueRow>
        <ValueRow label="Uptime">{formatUptime(server.uptime)}</ValueRow>
        <ValueRow label="Platform">{`${server.platform} (${server.hostname})`}</ValueRow>
      </Stack>
      <Stack gap="sm">
        <ValueRow label="Files stored">
          {`${formatFileSize(storage.totalStorageUsedBytes)} in ${storage.totalFileCount.toLocaleString()} files`}
        </ValueRow>
        <ValueRow label="Average per user">{formatFileSize(storage.averageStoragePerUserBytes)}</ValueRow>
        <ValueRow label="Default quota">{formatFileSize(storage.defaultQuotaBytes)}</ValueRow>
        <ValueRow label="Max file size">{formatFileSize(storage.maxFileSizeBytes)}</ValueRow>
        <ValueRow label="Users at 75–90% of quota">{storage.usersApproachingQuota.toLocaleString()}</ValueRow>
        {storage.storageByType.length > 0 && (
          <Stack gap="xs">
            <Text variant="name" as="h4">
              By type
            </Text>
            {storage.storageByType.map((item, index) => (
              <ValueRow key={item.type} label={byType[index]}>
                {`${formatFileSize(item.bytes)} · ${item.count.toLocaleString()} files`}
              </ValueRow>
            ))}
          </Stack>
        )}
      </Stack>
    </Stack>
  );
}
