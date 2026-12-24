/**
 * The inbox screen (C4 I1a): its quiet centre, and the old `?group=` deep link replaced by the conversation's own
 * route.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { KitProvider } from '../../../kit';
import inboxScreen, { InboxHome, mentionsScreen } from '../../../shell/lounge/screens/InboxScreen';
import { renderWithProviders } from '../../test-utils';
import type { CommunityResponseDto, UserRolesResponseDto } from '../../../api-client/types.gen';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const API = 'http://localhost:3000/api';

function serve({ communities = [] as unknown[], dms = [] as unknown[], actions = [] as string[] } = {}) {
  server.use(
    http.get(`${API}/community/mine`, () => HttpResponse.json(communities)),
    http.get(`${API}/direct-messages`, () => HttpResponse.json(dms)),
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: 'u-me', username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/instance`, () =>
      HttpResponse.json({ userId: 'u-me', resourceId: null, resourceType: 'INSTANCE', roles: [{ id: 'r', name: 'r', actions }] }),
    ),
  );
}

// The screen asks for these whatever a test is about; `serve()` answers them its own way. In a community, so the
// centre is the everyday one (with none, the first step replaces it once the list arrives).
beforeEach(() => {
  server.use(
    http.get(`${API}/community/mine`, () =>
      HttpResponse.json<CommunityResponseDto[]>([
        { id: 'c-1', name: 'Couch', description: null, avatar: null, banner: null, createdAt: '2025-01-01T00:00:00Z' },
      ]),
    ),
    http.get(`${API}/roles/my/instance`, () =>
      HttpResponse.json<UserRolesResponseDto>({ userId: 'u-me', resourceId: null, resourceType: null, roles: [] }),
    ),
  );
});

const FIRST_STEP = "You're not in any communities yet";

function Where() {
  const { pathname, search } = useLocation();
  return <output data-testid="where">{`${pathname}${search}`}</output>;
}

function setup(entry: string) {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <InboxHome />
      <Where />
    </KitProvider>,
    { routerProps: { initialEntries: [entry] } },
  );
}

const where = () => screen.getByTestId('where').textContent;

describe('InboxScreen', () => {
  it('the centre says to pick from the list', () => {
    setup('/direct-messages');
    expect(screen.getByRole('heading', { level: 1, name: 'Your inbox' })).toBeInTheDocument();
    expect(where()).toBe('/direct-messages');
  });

  it('the centre has a New message button that opens the picker', async () => {
    const { user } = setup('/direct-messages');
    await user.click(screen.getByRole('button', { name: 'New message' }));
    expect(await screen.findByRole('dialog', { name: 'New message' })).toBeInTheDocument();
  });

  it('with no conversations and no community: the first step, and a way to create one if you may', async () => {
    serve({ actions: ['CREATE_COMMUNITY'] });
    const { user } = setup('/direct-messages');
    expect(await screen.findByRole('heading', { level: 1, name: FIRST_STEP })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Your inbox' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Open communities' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'New message' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Create a community' }));
    expect(where()).toBe('/community/create');
  });

  it('without CREATE_COMMUNITY: ask for an invite, and open communities', async () => {
    serve();
    const { user } = setup('/direct-messages');
    expect(await screen.findByText(/Ask an admin of this server/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Create a community' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Open communities' }));
    expect(where()).toBe('/communities');
  });

  it.each([
    ['in a community', { communities: [{ id: 'c-1', name: 'Couch' }] }],
    ['with a conversation', { dms: [{ id: 'dm-1', isGroup: false, name: null, createdAt: '2026-01-01T00:00:00.000Z', members: [], lastMessage: null }] }],
  ])('%s: the inbox as ever', async (_name, data) => {
    serve(data);
    const { queryClient } = setup('/direct-messages');
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.getByRole('heading', { level: 1, name: 'Your inbox' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: FIRST_STEP })).toBeNull();
  });

  it('?group= (a notification, the call bar) opens the conversation route, with its highlight', async () => {
    setup('/direct-messages?group=dm-7&highlight=msg-3');
    await waitFor(() => expect(where()).toBe('/direct-messages/dm-7?highlight=msg-3'));
  });

  it('the inbox and its Mentions tab: the inbox left island, the list on a phone, no right island', () => {
    for (const screenDescriptor of [inboxScreen, mentionsScreen]) {
      expect(screenDescriptor).toMatchObject({ template: 'threeIslands', place: 'inbox', phonePane: 'left', right: null });
    }
  });
});
