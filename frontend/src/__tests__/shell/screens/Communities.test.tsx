/**
 * The communities list (`/communities`, #848 C4): the user's communities, the discoverable ones for an instance
 * admin, the create and join actions, and the loading, empty and error faces.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { Route, Routes, useLocation } from 'react-router-dom';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { CommunitiesBody } from '../../../shell/lounge/screens/CommunitiesScreen';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../utils/logger', () => ({
  logger: { error: vi.fn(), warn: vi.fn(), info: vi.fn(), debug: vi.fn(), log: vi.fn(), dev: vi.fn() },
}));

const API = 'http://localhost:3000/api';
const MINE = [
  { id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00.000Z' },
  { id: 'c-2', name: 'Lumen Studio', description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00.000Z' },
];
const DISCOVER = [
  ...MINE,
  { id: 'c-3', name: 'Friday LAN', description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00.000Z' },
];

let instanceActions: string[];
let mineStatus: number;

function Where(): React.JSX.Element {
  return <p data-testid="where">{`${useLocation().pathname}${useLocation().search}`}</p>;
}

function renderCommunities() {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/communities" element={<CommunitiesBody />} />
        <Route path="*" element={null} />
      </Routes>
      <Where />
    </KitProvider>,
    { routerProps: { initialEntries: ['/communities'] } },
  );
}

beforeEach(() => {
  instanceActions = ['CREATE_COMMUNITY'];
  mineStatus = 200;
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: 'u-me', username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/instance`, () =>
      HttpResponse.json({
        userId: 'u-me',
        resourceId: null,
        resourceType: 'INSTANCE',
        roles: [{ id: 'r-instance', name: 'Instance', actions: instanceActions }],
      }),
    ),
    http.get(`${API}/community/mine`, () =>
      mineStatus === 200 ? HttpResponse.json(MINE) : HttpResponse.json({ message: 'nope' }, { status: mineStatus }),
    ),
    http.get(`${API}/community`, () => HttpResponse.json(DISCOVER)),
  );
});

describe('The communities list', () => {
  it('shows the user\'s communities, links them, and offers create and join', async () => {
    renderCommunities();
    expect(await screen.findByRole('link', { name: /Couch Co-op/ })).toHaveAttribute('href', '#/community/c-1');
    expect(screen.getByRole('link', { name: /Lumen Studio/ })).toHaveAttribute('href', '#/community/c-2');
    expect(screen.getByRole('button', { name: 'Create a community' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Join with an invite' })).toBeInTheDocument();
  });

  it('Create a community opens the create screen', async () => {
    const { user } = renderCommunities();
    await user.click(await screen.findByRole('button', { name: 'Create a community' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/community/create');
  });

  it('without CREATE_COMMUNITY the create action is not offered', async () => {
    instanceActions = [];
    renderCommunities();
    expect(await screen.findByRole('link', { name: /Couch Co-op/ })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Create a community' })).toBeNull();
  });

  it('joins with an invite link pasted into the dialog', async () => {
    const { user } = renderCommunities();
    await user.click(await screen.findByRole('button', { name: 'Join with an invite' }));
    const field = screen.getByRole('textbox', { name: 'Invite link or code' });
    await user.type(field, 'https://chat.example/#/join/inv-123');
    await user.click(screen.getByRole('button', { name: 'Join' }));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/join/inv-123'));
  });

  it('an empty invite says what to enter', async () => {
    const { user } = renderCommunities();
    await user.click(await screen.findByRole('button', { name: 'Join with an invite' }));
    await user.click(screen.getByRole('button', { name: 'Join' }));
    expect(screen.getByText('Enter an invite link or code.')).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Join a community' })).toBeInTheDocument();
  });

  it('says when the user is in no community yet', async () => {
    server.use(http.get(`${API}/community/mine`, () => HttpResponse.json([])));
    renderCommunities();
    expect(await screen.findByText(/You're not in any community yet/)).toBeInTheDocument();
  });

  it('a failed list says so', async () => {
    mineStatus = 500;
    renderCommunities();
    expect(await screen.findByText("Couldn't load your communities")).toBeInTheDocument();
  });

  it('an instance admin also sees the communities they are not in', async () => {
    instanceActions = ['CREATE_COMMUNITY', 'READ_ALL_COMMUNITIES'];
    renderCommunities();
    expect(await screen.findByRole('heading', { name: 'Discover' })).toBeInTheDocument();
    expect(await screen.findByRole('link', { name: /Friday LAN/ })).toHaveAttribute('href', '#/community/c-3');
  });
});
