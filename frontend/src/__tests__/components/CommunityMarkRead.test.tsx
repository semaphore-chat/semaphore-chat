/** The classic community menus' "Mark all as read": the phone/tablet header and the desktop rail's right-click. */
import { describe, it, expect, vi } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { renderWithProviders } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../features/roles/useUserPermissions', () => ({ useCanPerformAction: () => false }));
vi.mock('../../components/Mobile/Navigation/MobileNavigationContext', () => ({
  useMobileNavigation: () => ({ openDrawer: vi.fn() }),
}));

import CommunityHeader from '../../components/Mobile/CommunityHeader';
import CommunityListItem from '../../components/CommunityList/CommunityListItem';
import type { Community } from '../../types/community.type';

function serve(unreadCount: number, status = 200) {
  const marked = vi.fn();
  server.use(
    http.get('http://localhost:3000/api/read-receipts/unread-counts', () =>
      HttpResponse.json([{ channelId: 'a', communityId: 'c1', unreadCount, mentionCount: 0 }]),
    ),
    http.post('http://localhost:3000/api/read-receipts/communities/c1/mark-read', () => {
      marked();
      return HttpResponse.json([], { status });
    }),
  );
  return marked;
}

const item = () => screen.findByRole('menuitem', { name: 'Mark all as read' });
const enabled = () => waitFor(async () => expect(await item()).not.toHaveAttribute('aria-disabled', 'true'));

const openHeaderMenu = async () => {
  const view = renderWithProviders(<CommunityHeader communityId="c1" />);
  await view.user.click(screen.getByRole('button', { name: 'Community options' }));
  return view;
};

const openRailMenu = () => {
  const view = renderWithProviders(
    <CommunityListItem community={{ id: 'c1', name: 'Couch' } as Community} isExpanded />,
  );
  fireEvent.contextMenu(screen.getByRole('button', { name: /Couch/ }), { clientX: 10, clientY: 10 });
  return view;
};

describe.each([
  ['the header menu', openHeaderMenu],
  ['the rail menu', openRailMenu],
])('%s', (_name, open) => {
  it('marks the community read', async () => {
    const marked = serve(2);
    const { user } = await open();
    await enabled();
    await user.click(await item());
    await waitFor(() => expect(marked).toHaveBeenCalledTimes(1));
  });

  it('is off with nothing unread', async () => {
    serve(0);
    await open();
    expect(await item()).toHaveAttribute('aria-disabled', 'true');
  });

  it('says when it failed', async () => {
    serve(2, 500);
    const { user } = await open();
    await enabled();
    await user.click(await item());
    expect(await screen.findByText("Couldn't mark all channels as read. Try again.")).toBeInTheDocument();
  });
});
