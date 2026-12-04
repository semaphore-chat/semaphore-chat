/**
 * Instance admin > Storage (shell/lounge/screens/instanceAdmin/StorageSection.tsx): the rows, the minimum filter and
 * sorting, pagination, the recalculation call and its error, and the permission gate.
 */
import { describe, expect, it, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { StorageSection } from '../../../../../shell/lounge/screens/instanceAdmin/StorageSection';
import type { AdminStorageRights } from '../../../../../data/instanceAdmin';
import type { UserStorageStatsDto } from '../../../../../api-client/types.gen';

const RIGHTS: AdminStorageRights = { read: true };

const storageUser = (overrides: Partial<UserStorageStatsDto> = {}): UserStorageStatsDto => ({
  userId: 'u-ada',
  username: 'ada',
  usedBytes: 512 * 1024 ** 2,
  quotaBytes: 1024 ** 3,
  fileCount: 12,
  percentUsed: 50,
  ...overrides,
});

const m = vi.hoisted(() => ({ recalculate: vi.fn(), storage: vi.fn() }));

vi.mock('../../../../../data/adminStorage', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../../data/adminStorage')>();
  return {
    ...actual,
    useStorageUsers: (...args: unknown[]) => m.storage(...args),
    useRecalculateStorage: () => ({ recalculate: m.recalculate, recalculating: false }),
  };
});

const render = (rights: AdminStorageRights = RIGHTS, path = '/admin/storage') =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <StorageSection rights={rights} onBack={() => {}} />
    </KitProvider>,
    { routerProps: { initialEntries: [path] } },
  );

const page = (users: UserStorageStatsDto[], total = users.length) => ({
  users,
  total,
  query: { isPending: false, isError: false, refetch: vi.fn() },
});

describe('StorageSection', () => {
  it('shows each account’s use in bytes and percent', () => {
    m.storage.mockReturnValue(page([storageUser()]));
    render();
    expect(screen.getByText('ada')).toBeInTheDocument();
    expect(screen.getByText('50.0%')).toBeInTheDocument();
    expect(screen.getAllByText('512 MB / 1 GB').length).toBeGreaterThan(0);
  });

  it('recalculates one account and reports the result', async () => {
    m.recalculate.mockResolvedValue(undefined);
    m.storage.mockReturnValue(page([storageUser()]));
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Recalculate storage for ada' }));
    expect(m.recalculate).toHaveBeenCalledWith('u-ada');
    expect(await screen.findByText("Recalculated ada's storage")).toBeInTheDocument();
  });

  it("shows the server's message when recalculation is refused", async () => {
    m.recalculate.mockRejectedValue({ statusCode: 403, message: 'Storage management is off on this instance.' });
    m.storage.mockReturnValue(page([storageUser()]));
    const { user } = render();
    await user.click(screen.getByRole('button', { name: 'Recalculate storage for ada' }));
    expect(await screen.findByText('Storage management is off on this instance.')).toBeInTheDocument();
  });

  it('filters by minimum use and pages through the list', async () => {
    m.storage.mockReturnValue(page([storageUser()], 60));
    const { user } = render();
    await user.type(screen.getByLabelText('Minimum % used'), '90');
    expect(m.storage).toHaveBeenLastCalledWith({ page: 0, perPage: 25, minPercent: 90 }, true);
    await user.click(screen.getByRole('button', { name: 'Next' }));
    expect(m.storage).toHaveBeenLastCalledWith({ page: 1, perPage: 25, minPercent: 90 }, true);
    expect(screen.getByText('Page 2 of 3')).toBeInTheDocument();
  });

  it('starts the minimum filter from the URL', () => {
    m.storage.mockReturnValue(page([storageUser({ percentUsed: 95 })]));
    render(RIGHTS, '/admin/storage?minPercent=90');
    expect(m.storage).toHaveBeenLastCalledWith({ page: 0, perPage: 25, minPercent: 90 }, true);
    expect(screen.getByLabelText('Minimum % used')).toHaveValue('90');
  });

  it('flips the sort order', async () => {
    m.storage.mockReturnValue(
      page([
        storageUser({ userId: 'u-a', username: 'ada', percentUsed: 10 }),
        storageUser({ userId: 'u-b', username: 'grace', percentUsed: 90 }),
      ]),
    );
    const { user } = render();
    const names = () => screen.getAllByText(/^(ada|grace)$/).map((node) => node.textContent);
    expect(names()).toEqual(['ada', 'grace']);
    await user.click(screen.getByRole('button', { name: 'Highest first' }));
    expect(names()).toEqual(['grace', 'ada']);
  });

  it('an empty filter result says so', () => {
    m.storage.mockReturnValue(page([], 0));
    render();
    expect(screen.getByText('No accounts yet.')).toBeInTheDocument();
  });

  it('a user without MANAGE_USER_STORAGE gets the no-access notice and sends no list request', () => {
    m.storage.mockReturnValue(page([]));
    render({ read: false });
    expect(m.storage).toHaveBeenLastCalledWith(expect.anything(), false);
    expect(screen.getByText("You don't have access")).toBeInTheDocument();
  });
});
