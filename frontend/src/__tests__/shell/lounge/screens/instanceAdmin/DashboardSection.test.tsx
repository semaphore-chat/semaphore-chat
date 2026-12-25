/**
 * Instance admin > Dashboard (shell/lounge/screens/instanceAdmin/DashboardSection.tsx): the attention notice, the
 * totals tiles linking to their pages, storage details and the no-permission state.
 */
import { describe, expect, it, vi } from 'vitest';
import type { JSX } from 'react';
import { screen, within } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { DashboardSection } from '../../../../../shell/lounge/screens/instanceAdmin/DashboardSection';
import type { InstanceStorageStatsDto } from '../../../../../api-client/types.gen';

const storage: InstanceStorageStatsDto = {
  totalStorageUsedBytes: 4 * 1024 ** 3,
  totalFileCount: 128,
  totalUserCount: 13,
  averageStoragePerUserBytes: 320 * 1024 ** 2,
  userStorageDistribution: { under25Percent: 10, under50Percent: 2, under75Percent: 1, under90Percent: 0, over90Percent: 0 },
  storageByType: [{ type: 'IMAGE', bytes: 2 * 1024 ** 3, count: 80 }],
  defaultQuotaBytes: 5 * 1024 ** 3,
  maxFileSizeBytes: 25 * 1024 ** 2,
  usersApproachingQuota: 0,
  usersOverQuota: 2,
  server: {
    memoryTotalBytes: 16 * 1024 ** 3,
    memoryUsedBytes: 6 * 1024 ** 3,
    memoryFreeBytes: 10 * 1024 ** 3,
    memoryUsedPercent: 37.5,
    cpuCores: 8,
    cpuModel: 'cpu',
    loadAverage: [0.5, 0.4, 0.3],
    diskTotalBytes: 512 * 1024 ** 3,
    diskUsedBytes: 0,
    diskFreeBytes: 512 * 1024 ** 3,
    diskUsedPercent: 0,
    platform: 'linux',
    hostname: 'box',
    uptime: 3 * 86400 + 4 * 3600,
  },
};

const { dashboard, refetch } = vi.hoisted(() => ({ dashboard: vi.fn(), refetch: vi.fn() }));

vi.mock('../../../../../data/instanceAdmin', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../../data/instanceAdmin')>();
  return { ...actual, useInstanceDashboard: dashboard };
});

function LocationProbe(): JSX.Element {
  const location = useLocation();
  return <p data-testid="location">{`${location.pathname}${location.search}`}</p>;
}

const SECTIONS = {
  dashboard: true,
  users: true,
  communities: true,
  invites: true,
  roles: true,
  storage: true,
  settings: true,
  signIn: false,
};

const render = (rights = { read: true }, sections = SECTIONS) =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <DashboardSection rights={rights} sections={sections} onBack={() => {}} />
      <LocationProbe />
    </KitProvider>,
  );

const loaded = (overrides: Record<string, unknown> = {}) => ({
  stats: {
    totalUsers: 1_234_567,
    totalCommunities: 42,
    totalChannels: 310,
    totalMessages: 166,
    activeInvites: 3,
    bannedUsers: 2,
  },
  statsQuery: { isPending: false, isError: false, refetch },
  storage,
  storageQuery: { isPending: false, isError: false, refetch },
  livekit: { status: 'healthy', configured: true },
  ...overrides,
});

describe('DashboardSection', () => {
  it('shows the totals, the over-quota notice and the storage details', () => {
    dashboard.mockReturnValue(loaded());
    render();
    expect(screen.getByText('1.2M')).toBeInTheDocument();
    expect(screen.getByText('Active invites')).toBeInTheDocument();
    expect(screen.getByText('2 users are over 90% of their storage quota')).toBeInTheDocument();
    expect(screen.getByText('Server disk')).toBeInTheDocument();
    expect(screen.getByText('linux (box)')).toBeInTheDocument();
    // The tile's name keeps the full count, not the compact display.
    expect(screen.getByRole('button', { name: 'Users: 1,234,567' })).toBeInTheDocument();
  });

  it('a tile goes to its page', async () => {
    dashboard.mockReturnValue(loaded());
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Users: 1,234,567' }));
    expect(screen.getByTestId('location')).toHaveTextContent('/admin/users');
  });

  it('the banned-users tile opens the filtered list', async () => {
    dashboard.mockReturnValue(loaded());
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Banned users: 2' }));
    expect(screen.getByTestId('location')).toHaveTextContent('/admin/users?status=banned');
  });

  it('the over-quota notice opens the storage list at its threshold', async () => {
    dashboard.mockReturnValue(loaded());
    const { user } = render();
    const alert = screen.getByText('2 users are over 90% of their storage quota').closest('[role="alert"]');
    expect(alert).not.toBeNull();
    await user.click(within(alert as HTMLElement).getByRole('button', { name: 'Storage' }));
    expect(screen.getByTestId('location')).toHaveTextContent('/admin/storage?minPercent=90');
  });

  it('a tile for a page this admin cannot open is not a link and says why', () => {
    dashboard.mockReturnValue(loaded());
    render({ read: true }, { ...SECTIONS, users: false });
    expect(screen.queryByRole('button', { name: 'Users: 1,234,567' })).toBeNull();
    // Both the Users and Banned users tiles point at the Users page.
    expect(screen.getAllByTitle("Your instance roles don't include access to Users.")).toHaveLength(2);
  });

  it('says all is well when nothing needs attention', () => {
    dashboard.mockReturnValue(loaded({ livekit: { status: 'healthy', configured: true }, storage: { ...storage, usersOverQuota: 0 } }));
    render();
    expect(screen.getByText('All good: nothing needs attention.')).toBeInTheDocument();
  });

  it('offers Try again when the storage and server status fails', async () => {
    dashboard.mockReturnValue(loaded({ storage: undefined, storageQuery: { isPending: false, isError: true, refetch } }));
    const { user } = render();
    const alert = screen.getByText("Couldn't load storage and server status").closest('[role="alert"]');
    expect(alert).not.toBeNull();
    await user.click(within(alert as HTMLElement).getByRole('button', { name: 'Try again' }));
    expect(refetch).toHaveBeenCalled();
  });

  it('a user without the stats permission gets the no-access notice', () => {
    dashboard.mockReturnValue(loaded());
    render({ read: false });
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
    expect(dashboard).toHaveBeenCalledWith(false);
  });
});
