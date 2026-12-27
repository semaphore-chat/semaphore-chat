/**
 * A community icon's own actions on the dock (right-click, long press, the context-menu key): Mark as read, what
 * the community's header menu offers, and Invite people. Real: the kit, the dock, the unread query. Fake: the
 * permissions, the mark-read request, the leave mutation, touch-first.
 */
import { describe, it, expect, vi, afterEach, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { createTestQueryClient, renderWithProviders } from '../../test-utils';
import { AppFrame, KitProvider } from '../../../kit';
import { VoiceProvider } from '../../../contexts/VoiceProvider';
import { ShellDockConnected } from '../../../shell/lounge/pieces/ShellDock';
import { userControllerGetProfileQueryKey } from '../../../api-client/@tanstack/react-query.gen';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const mocks = vi.hoisted(() => ({
  permissions: new Set<string>(),
  touch: false,
  markRead: vi.fn((..._args: unknown[]) => Promise.resolve()),
  leave: vi.fn(() => Promise.resolve()),
}));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => mocks.touch }));
vi.mock('../../../utils/markCommunityRead', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  markCommunityRead: mocks.markRead,
}));
vi.mock('../../../data/communitySettings', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../data/communitySettings')>();
  return {
    ...actual,
    useCommunitySettingsAccess: () => ({ ...actual.communitySettingsAccess(mocks.permissions, new Set()), ready: true }),
    useLeaveCommunity: () => ({ leave: mocks.leave }),
  };
});

const BASE = 'http://localhost:3000';
const community = (id: string, name: string) => ({ id, name, description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00Z' });

let path = '';
function Path(): null {
  path = useLocation().pathname;
  return null;
}

function renderDock() {
  server.use(
    http.get(`${BASE}/api/community/mine`, () => HttpResponse.json([community('c-1', 'Couch Co-op'), community('c-2', 'Lumen Studio')])),
    http.get(`${BASE}/api/read-receipts/unread-counts`, () =>
      HttpResponse.json([{ channelId: 'ch-studio', communityId: 'c-2', unreadCount: 4, mentionCount: 0 }]),
    ),
    http.get(`${BASE}/api/users/profile`, () => HttpResponse.json({ id: 'me', username: 'alexk' })),
  );
  const queryClient = createTestQueryClient();
  queryClient.setQueryData(userControllerGetProfileQueryKey(), { id: 'me', username: 'alexk' } as never);
  return renderWithProviders(
    <VoiceProvider>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <AppFrame>
          <ShellDockConnected current={{ kind: 'community', id: 'c-1' }} onOpenAll={() => undefined} />
          <Path />
        </AppFrame>
      </KitProvider>
    </VoiceProvider>,
    { queryClient, routerProps: { initialEntries: ['/community/c-1'] } },
  );
}

/** Right-clicks a community's icon once its name (with what it holds) is shown. */
async function openMenu(name: RegExp, label: string) {
  const icon = await screen.findByRole('link', { name });
  fireEvent.contextMenu(icon, { clientX: 20, clientY: 20 });
  return screen.findByRole('menu', { name: `${label} menu` });
}
const items = (menu: HTMLElement) => within(menu).getAllByRole('menuitem').map((item) => item.textContent);

let consoleError: ReturnType<typeof vi.spyOn>;
beforeEach(() => {
  mocks.permissions = new Set();
  mocks.touch = false;
  mocks.markRead.mockClear();
  mocks.leave.mockClear();
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

describe("a community icon's actions on the dock", () => {
  it('a plain member: Mark as read and Leave community; Mark as read marks that community, not the open one', async () => {
    const { user } = renderDock();
    await screen.findByRole('link', { name: 'Lumen Studio, new messages' });
    const menu = await openMenu(/^Lumen Studio/, 'Lumen Studio');
    expect(items(menu)).toEqual(['Mark as read', 'Entrance sound', 'Leave community']);
    await user.click(within(menu).getByRole('menuitem', { name: 'Mark as read' }));
    expect(mocks.markRead).toHaveBeenCalledWith(expect.anything(), 'c-2');
    expect(path).toBe('/community/c-1');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  });

  it('with nothing unread, Mark as read is off', async () => {
    renderDock();
    const menu = await openMenu(/^Couch Co-op/, 'Couch Co-op');
    expect(within(menu).getByRole('menuitem', { name: 'Mark as read' })).toHaveAttribute('aria-disabled', 'true');
  });

  it('a failed Mark as read says so', async () => {
    mocks.markRead.mockRejectedValueOnce(new Error('no'));
    const { user } = renderDock();
    await screen.findByRole('link', { name: 'Lumen Studio, new messages' });
    const menu = await openMenu(/^Lumen Studio/, 'Lumen Studio');
    await user.click(within(menu).getByRole('menuitem', { name: 'Mark as read' }));
    expect((await screen.findAllByText("Couldn't mark all channels as read. Try again.")).length).toBeGreaterThan(0);
  });

  it('with the rights: Invite people and Community settings, each opening its page', async () => {
    mocks.permissions = new Set(['CREATE_INVITE']);
    const { user } = renderDock();
    let menu = await openMenu(/^Lumen Studio/, 'Lumen Studio');
    expect(items(menu)).toEqual(['Mark as read', 'Invite people', 'Entrance sound', 'Community settings', 'Leave community']);
    await user.click(within(menu).getByRole('menuitem', { name: 'Invite people' }));
    await waitFor(() => expect(path).toBe('/community/c-2/settings/invites'));
    menu = await openMenu(/^Lumen Studio/, 'Lumen Studio');
    await user.click(within(menu).getByRole('menuitem', { name: 'Community settings' }));
    await waitFor(() => expect(path).toBe('/community/c-2/settings'));
  });

  it('Leave community asks first; leaving a community you are not in keeps you where you are', async () => {
    const { user } = renderDock();
    const menu = await openMenu(/^Lumen Studio/, 'Lumen Studio');
    await user.click(within(menu).getByRole('menuitem', { name: 'Leave community' }));
    const dialog = await screen.findByRole('dialog', { name: 'Leave Lumen Studio?' });
    expect(mocks.leave).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Leave community' }));
    await waitFor(() => expect(mocks.leave).toHaveBeenCalledTimes(1));
    expect((await screen.findAllByText('Left Lumen Studio')).length).toBeGreaterThan(0);
    expect(path).toBe('/community/c-1');
  });

  it('a long press on a touch screen opens the actions in a sheet, without opening the community', async () => {
    mocks.touch = true;
    renderDock();
    const icon = await screen.findByRole('link', { name: /^Lumen Studio/ });
    vi.useFakeTimers();
    fireEvent.pointerDown(icon, { pointerType: 'touch', clientX: 10, clientY: 10 });
    act(() => vi.advanceTimersByTime(600));
    fireEvent.pointerUp(icon, { pointerType: 'touch', clientX: 10, clientY: 10 });
    expect(fireEvent.click(icon)).toBe(false);
    vi.useRealTimers();
    const sheet = await screen.findByRole('dialog', { name: 'Lumen Studio' });
    expect(within(sheet).getByRole('button', { name: 'Leave community' })).toBeInTheDocument();
    expect(path).toBe('/community/c-1');
  });
});
