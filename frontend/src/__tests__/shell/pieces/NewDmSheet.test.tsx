/**
 * The "New message" picker (C4 I1b), connected: the debounced search, picking and unpicking, the button's words,
 * create then open the conversation, a failed create keeping the picks, and yourself left out of the results.
 */
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { useLocation } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { KitProvider } from '../../../kit';
import { NewDmSheetConnected } from '../../../shell/lounge/pieces/inbox/NewDmSheet';
import { newDmActionLabel } from '../../../shell/lounge/pieces/inbox/inboxModel';
import { AvatarCacheProvider } from '../../../contexts/AvatarCacheContext';
import { renderWithProviders } from '../../test-utils';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const BASE = 'http://localhost:3000/api';
const user = (id: string, username: string) => ({ id, username, displayName: null, avatarUrl: null });
const PEOPLE = [user('current-user-1', 'testuser'), user('u-aiko', 'aiko'), user('u-gracie', 'gracie')];

let searches: string[];
let created: Array<{ userIds: string[]; isGroup: boolean }>;
let failCreate: boolean;
let failSearch: boolean;

beforeEach(() => {
  searches = [];
  created = [];
  failCreate = false;
  failSearch = false;
  server.use(
    http.get(`${BASE}/users/search`, ({ request }) => {
      searches.push(new URL(request.url).searchParams.get('q') ?? '');
      if (failSearch) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      return HttpResponse.json(PEOPLE);
    }),
    http.post(`${BASE}/direct-messages`, async ({ request }) => {
      const body = (await request.json()) as { userIds: string[]; isGroup: boolean };
      created.push(body);
      if (failCreate) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      return HttpResponse.json({ id: 'dm-new' });
    }),
  );
});

function Where() {
  const { pathname } = useLocation();
  return <output data-testid="where">{pathname}</output>;
}

function setup(onClose = vi.fn()) {
  const view = renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <AvatarCacheProvider>
        <NewDmSheetConnected open onClose={onClose} />
      </AvatarCacheProvider>
      <Where />
    </KitProvider>,
    { routerProps: { initialEntries: ['/direct-messages'] } },
  );
  return { ...view, onClose };
}

const field = () => screen.findByRole('searchbox', { name: 'Find people' });
const dialog = () => screen.getByRole('dialog', { name: 'New message' });
const action = (name: 'Message' | 'Create group') => within(dialog()).getByRole('button', { name });

describe('newDmActionLabel', () => {
  it('Message for one person, Create group for two or more', () => {
    expect(newDmActionLabel(0)).toBe('Message');
    expect(newDmActionLabel(1)).toBe('Message');
    expect(newDmActionLabel(2)).toBe('Create group');
  });
});

describe('NewDmSheetConnected', () => {
  it('says what to do while nothing is typed, and Message is off', async () => {
    setup();
    await field();
    expect(within(dialog()).getByText(/Search for a person/)).toBeInTheDocument();
    expect(action('Message')).toBeDisabled();
    expect(searches).toEqual([]);
  });

  it('searches once typing pauses (300 ms), not on every key', async () => {
    const { user: typist } = setup();
    await typist.type(await field(), 'aik');
    await screen.findByRole('button', { name: 'aiko' });
    expect(searches).toEqual(['aik']);
  });

  it('leaves yourself out of the results', async () => {
    const { user: typist } = setup();
    await typist.type(await field(), 'a');
    await screen.findByRole('button', { name: 'aiko' });
    expect(screen.getByRole('button', { name: 'gracie' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'testuser' })).not.toBeInTheDocument();
  });

  it('picks and unpicks with the row, its checkbox and the chip; the button follows the count', async () => {
    const { user: typist } = setup();
    await typist.type(await field(), 'a');
    await typist.click(await screen.findByRole('button', { name: 'aiko' }));
    const box = within(dialog()).getByRole('checkbox', { name: 'Select aiko' });
    expect(box).toBeChecked();
    expect(within(dialog()).getByRole('button', { name: 'Remove aiko' })).toBeInTheDocument();
    expect(action('Message')).toBeEnabled();

    await typist.click(within(dialog()).getByRole('checkbox', { name: 'Select gracie' }));
    expect(action('Create group')).toBeEnabled();

    await typist.click(box);
    expect(box).not.toBeChecked();
    expect(action('Message')).toBeEnabled();

    await typist.click(within(dialog()).getByRole('button', { name: 'Remove gracie' }));
    expect(action('Message')).toBeDisabled();
  });

  it('creates a direct message, closes, and opens its conversation', async () => {
    const { user: typist, onClose } = setup();
    await typist.type(await field(), 'a');
    await typist.click(await screen.findByRole('button', { name: 'aiko' }));
    await typist.click(action('Message'));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages/dm-new'));
    expect(created).toEqual([{ userIds: ['u-aiko'], isGroup: false }]);
    expect(onClose).toHaveBeenCalled();
  });

  it('creates a group from two or more people', async () => {
    const { user: typist } = setup();
    await typist.type(await field(), 'a');
    await typist.click(await screen.findByRole('button', { name: 'aiko' }));
    await typist.click(screen.getByRole('button', { name: 'gracie' }));
    await typist.click(action('Create group'));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages/dm-new'));
    expect(created).toEqual([{ userIds: ['u-aiko', 'u-gracie'], isGroup: true }]);
  });

  it('a failed create keeps the picks, stays open and says so', async () => {
    failCreate = true;
    const { user: typist, onClose } = setup();
    await typist.type(await field(), 'a');
    await typist.click(await screen.findByRole('button', { name: 'aiko' }));
    await typist.click(action('Message'));
    expect(await screen.findByText(/Couldn't start the conversation/)).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages');
    expect(screen.getByTestId('where').textContent).not.toContain('dm-new');
    expect(within(dialog()).getByRole('checkbox', { name: 'Select aiko' })).toBeChecked();
    expect(action('Message')).toBeEnabled();
  });

  it('says when no one is found', async () => {
    server.use(http.get(`${BASE}/users/search`, () => HttpResponse.json([])));
    const { user: typist } = setup();
    await typist.type(await field(), 'zebra');
    expect(await within(dialog()).findByText('No one called “zebra”')).toBeInTheDocument();
  });

  it('a failed search shows the error with Try again, which searches again', async () => {
    failSearch = true;
    const { user: typist } = setup();
    await typist.type(await field(), 'aik');
    expect(await within(dialog()).findByText("Couldn't search for people")).toBeInTheDocument();
    failSearch = false;
    await typist.click(within(dialog()).getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('button', { name: 'aiko' })).toBeInTheDocument();
  });
});
