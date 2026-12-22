/**
 * Classic community settings > Members: adding someone searches GET /users/search (#686), since GET /users needs the
 * instance's READ_USER and refuses a community admin.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { renderWithProviders } from '../test-utils';
import MemberManagement from '../../components/Community/MemberManagement';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../features/roles/useUserPermissions', () => ({
  useUserPermissions: () => ({ hasPermissions: true }),
}));
vi.mock('../../components/Common/UserAvatar', () => ({ default: () => null }));

const API = 'http://localhost:3000/api';
const account = (id: string, username: string) => ({ id, username, displayName: null });

let searches: { q: string | null; communityId: string | null }[];
let added: unknown[];
let failSearch: boolean;

beforeEach(() => {
  searches = [];
  added = [];
  failSearch = false;
  server.use(
    http.get(`${API}/membership/community/c-1`, () => HttpResponse.json({ members: [] })),
    http.get(`${API}/users`, () => HttpResponse.json({ message: 'Forbidden resource' }, { status: 403 })),
    http.get(`${API}/users/search`, ({ request }) => {
      const params = new URL(request.url).searchParams;
      searches.push({ q: params.get('q'), communityId: params.get('communityId') });
      if (failSearch) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      const q = params.get('q') ?? '';
      return HttpResponse.json(q !== '' && 'diego'.startsWith(q) ? [account('u-diego', 'diego')] : []);
    }),
    http.post(`${API}/membership`, async ({ request }) => {
      added.push(await request.json());
      return HttpResponse.json({ id: 'm-1' }, { status: 201 });
    }),
  );
});

describe('MemberManagement add members', () => {
  it('searches for people and adds the one picked', async () => {
    const { user } = renderWithProviders(<MemberManagement communityId="c-1" />);
    expect(await screen.findByText('Search by name or username to find people to add.')).toBeInTheDocument();
    await user.type(screen.getByRole('searchbox', { name: 'Search users' }), 'die');
    await user.click(await screen.findByRole('button', { name: 'Add' }));
    expect(searches).toContainEqual({ q: 'die', communityId: 'c-1' });
    expect(searches.map((search) => search.q)).not.toContain('d');
    await waitFor(() => expect(added).toEqual([{ userId: 'u-diego', communityId: 'c-1' }]));
  });

  it('says why someone could not be added, until the next search', async () => {
    server.use(
      http.post(`${API}/membership`, () =>
        HttpResponse.json({ statusCode: 403, message: 'User is banned from this community' }, { status: 403 }),
      ),
    );
    const { user } = renderWithProviders(<MemberManagement communityId="c-1" />);
    const search = await screen.findByRole('searchbox', { name: 'Search users' });
    await user.type(search, 'die');
    await user.click(await screen.findByRole('button', { name: 'Add' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('User is banned from this community');
    await user.type(search, 'g');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('says when a search finds no one', async () => {
    const { user } = renderWithProviders(<MemberManagement communityId="c-1" />);
    await user.type(await screen.findByRole('searchbox', { name: 'Search users' }), 'zz');
    expect(await screen.findByText('No users found. People already in this community aren’t listed.')).toBeInTheDocument();
  });

  it('reports a failed search', async () => {
    failSearch = true;
    const { user } = renderWithProviders(<MemberManagement communityId="c-1" />);
    await user.type(await screen.findByRole('searchbox', { name: 'Search users' }), 'die');
    expect(await screen.findByText('Failed to load users. Please try again.', {}, { timeout: 4000 })).toBeInTheDocument();
  });
});

describe('MemberManagement member rows', () => {
  it('keeps a cut-off name readable and both row actions available', async () => {
    const username = 'bartholomew_featherstonehaugh_of_the_release_team';
    server.use(
      http.get(`${API}/membership/community/c-1`, () =>
        HttpResponse.json({
          members: [{ id: 'm-1', userId: 'u-1', communityId: 'c-1', user: account('u-1', username) }],
        }),
      ),
    );
    renderWithProviders(<MemberManagement communityId="c-1" />);
    expect(await screen.findByText(username)).toHaveAttribute('title', username);
    expect(screen.getByRole('button', { name: 'Manage roles' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove member' })).toBeInTheDocument();
  });
});
