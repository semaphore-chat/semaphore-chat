/**
 * Instance admin > Storage (#848 C4): each account's use of its quota, a minimum-usage filter, sorting by percentage
 * and the per-user recalculation. All of it needs `MANAGE_USER_STORAGE`.
 */
import { useState, type JSX } from 'react';
import { useSearchParams } from 'react-router-dom';
import {
  Alert,
  Button,
  Icon,
  IconButton,
  ListRow,
  LinearProgress,
  Pill,
  SelectField,
  Stack,
  Table,
  Text,
  TextField,
  useToasts,
  useWidthRange,
  type TableRow,
} from '../../../../kit';
import type { UserStorageStatsDto } from '../../../../api-client/types.gen';
import {
  sortStorageUsers,
  storageTone,
  useRecalculateStorage,
  useStorageUsers,
  type StorageSort,
} from '../../../../data/adminStorage';
import type { AdminStorageRights } from '../../../../data/instanceAdmin';
import { formatFileSize, getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { AdminHeading, EmptyLine, FilterRow, LoadError, LoadingRows, NoAccess } from './parts';

const PER_PAGE_OPTIONS = [
  { value: '10', label: '10 a page' },
  { value: '25', label: '25 a page' },
  { value: '50', label: '50 a page' },
  { value: '100', label: '100 a page' },
];

function fileCountLabel(count: number): string {
  return `${count.toLocaleString()} ${count === 1 ? 'file' : 'files'}`;
}

function Usage({ user }: { user: UserStorageStatsDto }): JSX.Element {
  return (
    <Stack gap="xs">
      <Text variant="small" tone="secondary">
        {`${formatFileSize(user.usedBytes)} / ${formatFileSize(user.quotaBytes)}`}
      </Text>
      <LinearProgress label={`${user.username}: ${user.percentUsed.toFixed(1)}% used`} value={Math.min(user.percentUsed, 100)} tone={storageTone(user.percentUsed)} />
    </Stack>
  );
}

function Percent({ percent }: { percent: number }): JSX.Element {
  const tone = percent > 90 ? 'danger' : percent > 75 ? 'warning' : 'neutral';
  return (
    <Pill size="sm" tone={tone}>
      {`${percent.toFixed(1)}%`}
    </Pill>
  );
}

export function StorageSection({ rights, onBack }: { rights: AdminStorageRights; onBack: () => void }): JSX.Element {
  const [searchParams] = useSearchParams();
  const [page, setPage] = useState(0);
  const [perPage, setPerPage] = useState(25);
  // `?minPercent=90` (the dashboard's over-quota notice) starts the filter there.
  const [minPercent, setMinPercent] = useState(() => {
    const initial = searchParams.get('minPercent') ?? '';
    return /^\d+$/.test(initial) ? initial : '';
  });
  const [sort, setSort] = useState<StorageSort>('desc');
  const { users, total, query } = useStorageUsers(
    {
      page,
      perPage,
      minPercent: minPercent === '' ? null : Number(minPercent),
    },
    rights.read,
  );
  const { recalculate, recalculating } = useRecalculateStorage();
  const toasts = useToasts();
  const phone = useWidthRange() === 'phone';
  const asRows = useWidthRange() !== 'wide';
  const sorted = sortStorageUsers(users, sort);
  const lastPage = Math.max(0, Math.ceil(total / perPage) - 1);

  if (!rights.read) return <NoAccess title="Storage" onBack={onBack} />;

  const recalculateOne = async (user: UserStorageStatsDto) => {
    try {
      await recalculate(user.userId);
      toasts.show({ id: 'admin-storage-recalculated', tone: 'positive', message: `Recalculated ${user.username}'s storage` });
    } catch (error) {
      logger.error("Failed to recalculate a user's storage:", error);
      toasts.show({
        id: 'admin-storage-recalculated',
        tone: 'danger',
        message: getErrorMessage(error, "Couldn't recalculate their storage. Try again."),
      });
    }
  };

  const action = (user: UserStorageStatsDto) => (
    <IconButton
      icon="LoaderCircle"
      label={`Recalculate storage for ${user.username}`}
      size={phone ? 'md' : 'sm'}
      disabled={recalculating}
      onClick={() => void recalculateOne(user)}
    />
  );

  let body: JSX.Element;
  if (query.isPending) {
    body = <LoadingRows label="Loading user storage" rows={5} />;
  } else if (query.isError && users.length === 0) {
    body = <LoadError title="Storage" onRetry={() => void query.refetch()} />;
  } else if (users.length === 0) {
    body = (
      <EmptyLine>
        {minPercent === '' ? 'No accounts yet.' : `No one uses at least ${minPercent}% of their quota.`}
      </EmptyLine>
    );
  } else if (asRows) {
    body = (
      <div role="list" aria-label="User storage">
        {sorted.map((user) => (
          <div role="listitem" key={user.userId}>
            <ListRow
              size="lg"
              primary={user.username}
              secondary={`${fileCountLabel(user.fileCount)} · ${formatFileSize(user.usedBytes)} of ${formatFileSize(user.quotaBytes)}`}
              leading={<Percent percent={user.percentUsed} />}
              trailing={action(user)}
            />
          </div>
        ))}
      </div>
    );
  } else {
    const rows: TableRow[] = sorted.map((user) => ({
      id: user.userId,
      cells: {
        user: <Text variant="name">{user.username}</Text>,
        usage: <Usage user={user} />,
        percent: <Percent percent={user.percentUsed} />,
        files: fileCountLabel(user.fileCount),
        actions: action(user),
      },
    }));
    body = (
      <Table
        label="User storage"
        columns={[
          { id: 'user', header: 'User' },
          { id: 'usage', header: 'Storage used' },
          { id: 'percent', header: '% used' },
          { id: 'files', header: 'Files', align: 'end' },
          { id: 'actions', header: 'Actions', align: 'end' },
        ]}
        rows={rows}
      />
    );
  }

  return (
    <Stack gap="lg">
      <AdminHeading title="Storage" description="How much of their quota each account uses." />
      <FilterRow>
        <TextField
          label="Minimum % used"
          type="text"
          startIcon="Search"
          placeholder="Min % used"
          value={minPercent}
          onChange={(value) => {
            if (value === '' || /^\d+$/.test(value)) {
              setMinPercent(value);
              setPage(0);
            }
          }}
        />
        <SelectField
          label="Rows a page"
          value={String(perPage)}
          onChange={(value) => {
            setPerPage(Number(value));
            setPage(0);
          }}
          options={PER_PAGE_OPTIONS}
        />
      </FilterRow>
      <Stack gap="sm" direction="row" wrap>
        <Button variant="soft" size="sm" onClick={() => setSort((was) => (was === 'desc' ? 'asc' : 'desc'))} startIcon={<Icon name="ChevronUp" size="sm" />}>
          {sort === 'desc' ? 'Highest first' : 'Lowest first'}
        </Button>
        <Stack fill align="start" gap="xs">
          <Text tone="secondary">{`${total.toLocaleString()} accounts`}</Text>
        </Stack>
      </Stack>
      {body}
      <Stack gap="sm" direction="row" wrap>
        <Button variant="soft" size="sm" disabled={page === 0} onClick={() => setPage((was) => Math.max(0, was - 1))}>
          Previous
        </Button>
        <Text tone="secondary">{`Page ${page + 1} of ${lastPage + 1}`}</Text>
        <Button variant="soft" size="sm" disabled={page >= lastPage} onClick={() => setPage((was) => was + 1)}>
          Next
        </Button>
        {recalculating && <Alert severity="info">Recalculating…</Alert>}
      </Stack>
    </Stack>
  );
}
