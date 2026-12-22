/**
 * Create a community in the new shell (`/community/create`, #848 C4, U3a): the form, its validation, the server's
 * answer, and the screen without `CREATE_COMMUNITY`.
 */
import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { HashRouter, Route, Routes, useLocation, useNavigate, type NavigateFunction } from 'react-router-dom';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import createCommunityScreen from '../../../shell/lounge/screens/CreateCommunityScreen';
import { forgetRouteMemory, notePathname } from '../../../shell/routeMemory';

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
let instanceActions: string[];
let created: unknown[];
let fail: boolean;

beforeEach(() => {
  instanceActions = ['CREATE_COMMUNITY'];
  created = [];
  fail = false;
  forgetRouteMemory();
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: 'u-me', username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/instance`, () =>
      HttpResponse.json({ userId: 'u-me', resourceId: null, resourceType: 'INSTANCE', roles: [{ id: 'r', name: 'r', actions: instanceActions }] }),
    ),
    http.post(`${API}/community`, async ({ request }) => {
      created.push(await request.json());
      if (fail) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      return HttpResponse.json({ id: 'c-new', name: 'x', description: null, avatar: null, banner: null, createdAt: '2026-01-01T00:00:00.000Z' }, { status: 201 });
    }),
  );
});

let navigate: NavigateFunction;

function Where(): React.JSX.Element {
  navigate = useNavigate();
  return <p data-testid="where">{useLocation().pathname}</p>;
}

const Body = createCommunityScreen.template === 'bare' ? createCommunityScreen.Body : () => null;

function renderCreate(entries: string[] = ['/community/create']) {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/community/create" element={<Body params={{}} />} />
        <Route path="*" element={null} />
      </Routes>
      <Where />
    </KitProvider>,
    { routerProps: { initialEntries: entries, initialIndex: entries.length - 1 } },
  );
}

describe('Create a community', () => {
  it('creates it with the trimmed name and description, then opens it', async () => {
    const { user } = renderCreate();
    await user.type(await screen.findByRole('textbox', { name: /Community name/ }), '  Couch Co-op ');
    await user.type(screen.getByRole('textbox', { name: /Description/ }), 'Games');
    await user.click(screen.getByRole('button', { name: 'Create community' }));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/community/c-new'));
    expect(created).toEqual([{ name: 'Couch Co-op', description: 'Games' }]);
  });

  it('an empty description is null; a missing name says so and sends nothing', async () => {
    const { user } = renderCreate();
    await user.click(await screen.findByRole('button', { name: 'Create community' }));
    expect(await screen.findByText('Enter a name for the community.')).toBeInTheDocument();
    expect(created).toEqual([]);
    await user.type(screen.getByRole('textbox', { name: /Community name/ }), 'ab');
    await user.click(screen.getByRole('button', { name: 'Create community' }));
    await waitFor(() => expect(created).toEqual([{ name: 'ab', description: null }]));
  });

  it('a failure says so and keeps what was typed', async () => {
    fail = true;
    const { user } = renderCreate();
    await user.type(await screen.findByRole('textbox', { name: /Community name/ }), 'Couch');
    await user.click(screen.getByRole('button', { name: 'Create community' }));
    expect(await screen.findByText("Couldn't create the community. Try again.")).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /Community name/ })).toHaveValue('Couch');
    expect(screen.getByTestId('where')).toHaveTextContent('/community/create');
  });

  /** On the hash router, as the app: Cancel reads the router's index in `history.state`. */
  function renderOnHash(from: string) {
    window.history.replaceState(null, '', `#${from}`);
    return renderWithProviders(
      <HashRouter>
        <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
          <Routes>
            <Route path="/community/create" element={<Body params={{}} />} />
            <Route path="*" element={null} />
          </Routes>
          <Where />
        </KitProvider>
      </HashRouter>,
      { withRouter: false },
    );
  }
  const where = () => screen.getByTestId('where').textContent;

  it('Cancel goes back to the screen before', async () => {
    const { user } = renderOnHash('/community/c-1');
    await act(() => navigate('/community/create'));
    await user.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(where()).toBe('/community/c-1'));
  });

  it('Cancel on a link opened on its own goes home', async () => {
    const { user } = renderOnHash('/community/create');
    await user.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(where()).toBe('/'));
  });

  it("Cancel on the first entry, after the browser's Back, goes home", async () => {
    const { user } = renderOnHash('/community/create');
    await act(() => navigate('/friends'));
    act(() => window.history.back());
    await waitFor(() => expect(where()).toBe('/community/create'));
    // The frame's memory says another screen was shown before: it is ahead in history, not below.
    notePathname('/friends');
    notePathname('/community/create');
    await user.click(await screen.findByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(where()).toBe('/'));
  });

  it('without CREATE_COMMUNITY it says so instead of the form', async () => {
    instanceActions = [];
    renderCreate();
    expect(await screen.findByText(/You can't create communities on this server/)).toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: /Community name/ })).toBeNull();
  });
});
