/**
 * The dock's numbers for a cache state, through the real socket handlers: a community's count is the sum of its
 * text channels' mentions; its new-messages dot means unread and no mention; the Inbox is every unread direct
 * message conversation's count plus every text channel mention.
 */
import { describe, it, expect, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { createTestQueryClient, renderWithProviders } from '../../test-utils';
import { AppFrame, KitProvider } from '../../../kit';
import { VoiceProvider } from '../../../contexts/VoiceProvider';
import { RoomContext } from '../../../contexts/RoomContextDef';
import { BottomChromeProvider } from '../../../contexts/BottomChromeContext';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { ShellDockConnected } from '../../../shell/lounge/pieces/ShellDock';
import { handleNewMessage, handleReadReceiptUpdated } from '../../../socket-hub/handlers/messageHandlers';
import { handleNewNotification } from '../../../socket-hub/handlers/notificationHandlers';
import { userControllerGetProfileQueryKey } from '../../../api-client/@tanstack/react-query.gen';
import { NotificationType } from '../../../types/notification.type';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
const BASE = 'http://localhost:3000';

const NAMES = { 'c-1': 'Couch Co-op', 'c-2': 'Lumen Studio', 'c-3': 'Friday LAN' } as const;
type CommunityId = keyof typeof NAMES;
const IDS = Object.keys(NAMES) as CommunityId[];

// The voice channel's unread and mentions: the dock counts neither.
const COUNTS = [
  { channelId: 'ch-couch-general', communityId: 'c-1', unreadCount: 0, mentionCount: 0 },
  { channelId: 'ch-couch-clips', communityId: 'c-1', unreadCount: 0, mentionCount: 0 },
  { channelId: 'ch-lumen-general', communityId: 'c-2', unreadCount: 6, mentionCount: 2 },
  { channelId: 'ch-lumen-design', communityId: 'c-2', unreadCount: 1, mentionCount: 1 },
  { channelId: 'ch-lan-lfg', communityId: 'c-3', channelType: 'TEXT', unreadCount: 4, mentionCount: 0 },
  { channelId: 'ch-lan-voice', communityId: 'c-3', channelType: 'VOICE', unreadCount: 7, mentionCount: 5 },
  { directMessageGroupId: 'dm-aiko', unreadCount: 3, mentionCount: 3 },
  { directMessageGroupId: 'dm-kwam3', unreadCount: 2, mentionCount: 0 },
];

function renderDock() {
  server.use(
    http.get(`${BASE}/api/community/mine`, () =>
      HttpResponse.json(IDS.map((id) => ({ id, name: NAMES[id], description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00Z' }))),
    ),
    http.get(`${BASE}/api/read-receipts/unread-counts`, () => HttpResponse.json(COUNTS)),
    http.get(`${BASE}/api/users/profile`, () => HttpResponse.json({ id: 'me', username: 'alexk' })),
  );
  const queryClient = createTestQueryClient();
  queryClient.setQueryData(userControllerGetProfileQueryKey(), { id: 'me', username: 'alexk' } as never);
  return renderWithProviders(
    <FileCacheProvider>
    <BottomChromeProvider>
      <VoiceProvider>
        <RoomContext.Provider value={{ room: null, setRoom: () => undefined, getRoom: () => null }}>
          <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
            <AppFrame>
              <ShellDockConnected current={{ kind: 'community', id: 'c-1' }} onOpenAll={() => undefined} />
            </AppFrame>
          </KitProvider>
        </RoomContext.Provider>
      </VoiceProvider>
    </BottomChromeProvider>
    </FileCacheProvider>,
    { queryClient, routerProps: { initialEntries: ['/'] } },
  );
}

/** What the dock shows (its accessible names carry exactly what is drawn). */
function dock() {
  const nav = screen.getByRole('navigation', { name: 'Communities' });
  const inboxName = within(nav).getByRole('button', { name: /^Inbox/ }).getAttribute('aria-label') ?? '';
  const inbox = Number(/(\d+) unread/.exec(inboxName)?.[1] ?? 0);
  const perCommunity = Object.fromEntries(
    IDS.map((id) => {
      const item = nav.querySelector<HTMLElement>(`a[href="#/community/${id}"]`);
      const name = item?.getAttribute('aria-label') ?? '';
      return [id, { count: Number(/(\d+) mentions?/.exec(name)?.[1] ?? 0), dot: name.endsWith('new messages'), drawnDot: item?.querySelector('[data-kit-new-messages]') != null }];
    }),
  ) as Record<CommunityId, { count: number; dot: boolean; drawnDot: boolean }>;
  return { inbox, perCommunity };
}

/** `[count, dot]` per community, and the Inbox; the drawn dot always matches the announced one. */
function expectDock(inbox: number, communities: Record<CommunityId, [number, boolean]>) {
  const shown = dock();
  expect(shown.inbox, 'Inbox').toBe(inbox);
  for (const id of IDS) {
    const [count, dot] = communities[id];
    expect(shown.perCommunity[id], NAMES[id]).toEqual({ count, dot, drawnDot: dot });
  }
}

describe('dock badges, one query client', () => {
  it('shows the loaded counts, and follows live socket events', async () => {
    const consoleError = vi.spyOn(console, 'error');
    const { queryClient } = renderDock();
    await waitFor(() => expect(dock().perCommunity['c-2'].count).toBe(3));
    expectDock(8, { 'c-1': [0, false], 'c-2': [3, false], 'c-3': [0, true] });

    // A message in a quiet community, a mention in another, a read in a third. The mention handler refetches
    // the counts (#817), so the server answers with all three applied.
    const after = COUNTS.map((c) =>
      c.channelId === 'ch-couch-clips'
        ? { ...c, unreadCount: 1 }
        : c.channelId === 'ch-lan-lfg'
          ? { ...c, mentionCount: 1 }
          : c.channelId === 'ch-lumen-design'
            ? { ...c, unreadCount: 0, mentionCount: 0 }
            : c,
    );
    server.use(http.get(`${BASE}/api/read-receipts/unread-counts`, () => HttpResponse.json(after)));
    await act(async () => {
      await handleNewMessage({ message: { id: 'm-1', channelId: 'ch-couch-clips', directMessageGroupId: null, authorId: 'pri' } as never }, queryClient);
      handleNewNotification(
        {
          notificationId: 'n-1',
          type: NotificationType.USER_MENTION,
          messageId: 'm-2',
          channelId: 'ch-lan-lfg',
          communityId: 'c-3',
          channelName: 'lfg',
          directMessageGroupId: null,
          authorId: 'kwam3',
          author: { id: 'kwam3', username: 'kwam3', displayName: null, avatarUrl: null },
          message: { id: 'm-2', channelId: 'ch-lan-lfg', directMessageGroupId: null, spans: [] },
          createdAt: '2026-11-15T00:00:00Z',
          read: false,
        } as never,
        queryClient,
      );
      handleReadReceiptUpdated({ channelId: 'ch-lumen-design', directMessageGroupId: null, lastReadMessageId: 'm-8' } as never, queryClient);
    });
    await waitFor(() => expect(dock().perCommunity['c-3'].count).toBe(1));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expectDock(5 + 2 + 1, { 'c-1': [0, true], 'c-2': [2, false], 'c-3': [1, false] });
    expect(consoleError).not.toHaveBeenCalled();
    consoleError.mockRestore();
  });
});
