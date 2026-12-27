/**
 * The "Entrance sound" dialog (`shell/lounge/pieces/community/EntranceSoundDialog`) connected to the real data hook
 * on MSW: what each state shows, saving at once and going back when the server refuses.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { QueryClientProvider } from '@tanstack/react-query';
import { server } from '../../msw/server';
import { createTestQueryClient } from '../../test-utils';
import { renderWithKit } from '../../test-utils/renderWithKit';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
const me = vi.hoisted(() => ({ role: 'USER' }));
vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me', role: me.role } }) }));
vi.mock('../../../data/communities', () => ({ useCommunity: () => ({ community: { name: 'Couch Co-op' } }) }));
vi.mock('../../../hooks/useAuthenticatedFile', () => ({ useAuthenticatedFile: () => ({ blobUrl: 'blob:sound', error: null }) }));

import { EntranceSoundDialog } from '../../../shell/lounge/pieces/community/EntranceSoundDialog';
import { entranceState } from '../../../data/entranceSound';

const BASE = 'http://localhost:3000';
const ENTRANCE = `${BASE}/api/soundboard/community/c-1/entrance`;
const NOTE = 'Plays for everyone when you join a voice channel in Couch Co-op. Up to 6 seconds.';
const SOUNDS = [
  { id: 's-1', communityId: 'c-1', name: 'Airhorn', emoji: '📣', fileId: 'f-1' },
  { id: 's-2', communityId: 'c-1', name: 'Oof', emoji: null, fileId: 'f-2' },
];
const RIGHTS = ['READ_SOUNDBOARD_SOUND', 'SPEAK'];

let puts: unknown[] = [];

function serve({
  soundId = null as string | null,
  soundDeleted = false,
  sounds = SOUNDS,
  actions = RIGHTS,
  put = (body: { soundId: string | null }) => HttpResponse.json({ communityId: 'c-1', soundId: body.soundId, soundDeleted: false }) as Response,
} = {}) {
  let stored = { communityId: 'c-1', soundId, soundDeleted };
  server.use(
    http.get(ENTRANCE, () => HttpResponse.json(stored)),
    http.put(ENTRANCE, async ({ request }) => {
      const body = (await request.json()) as { soundId: string | null };
      puts.push(body);
      const response = put(body);
      if (response.ok) stored = { communityId: 'c-1', soundId: body.soundId, soundDeleted: false };
      return response;
    }),
    http.get(`${BASE}/api/soundboard/community/c-1`, () =>
      actions.includes('READ_SOUNDBOARD_SOUND') ? HttpResponse.json(sounds) : new HttpResponse(null, { status: 403 }),
    ),
    http.get(`${BASE}/api/roles/my/community/c-1`, () => HttpResponse.json({ roles: [{ id: 'r', actions }] })),
  );
}

function open(onClose = vi.fn()) {
  return renderWithKit(
    <QueryClientProvider client={createTestQueryClient()}>
      <EntranceSoundDialog communityId="c-1" open onClose={onClose} />
    </QueryClientProvider>,
  );
}

const field = () => screen.findByRole('combobox', { name: 'Entrance sound' });

async function pick(user: ReturnType<typeof open>['user'], name: string) {
  await user.click(await field());
  await user.click(within(await screen.findByRole('listbox')).getByRole('option', { name }));
}

beforeEach(() => {
  puts = [];
  me.role = 'USER';
});

describe('EntranceSoundDialog', () => {
  it('saves a pick at once and can go back to None', async () => {
    serve();
    const { user } = open();
    expect(await field()).toHaveTextContent('None');
    expect(screen.getByText(NOTE)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Play' })).toBeDisabled();
    await pick(user, '📣 Airhorn');
    await waitFor(() => expect(puts).toEqual([{ soundId: 's-1' }]));
    expect(await field()).toHaveTextContent('Airhorn');
    expect(screen.getByRole('button', { name: 'Play' })).toBeEnabled();
    await pick(user, 'None');
    await waitFor(() => expect(puts).toEqual([{ soundId: 's-1' }, { soundId: null }]));
  });

  it('goes back to the old value and says so when the save fails', async () => {
    serve({ soundId: 's-2', put: () => new HttpResponse(null, { status: 500 }) });
    const { user } = open();
    await waitFor(async () => expect(await field()).toHaveTextContent('Oof'));
    await pick(user, '📣 Airhorn');
    expect(await screen.findByText("Couldn't save your entrance sound. Try again.")).toBeInTheDocument();
    expect(await field()).toHaveTextContent('Oof');
  });

  it('says a picked sound was deleted, and None can still be picked', async () => {
    serve({ soundDeleted: true });
    const { user } = open();
    expect(await screen.findByText('The sound you picked was deleted. Pick another one.')).toBeInTheDocument();
    await pick(user, 'None');
    await waitFor(() => expect(puts).toEqual([{ soundId: null }]));
  });

  it('says when the community has no sounds', async () => {
    serve({ sounds: [] });
    open();
    expect(await screen.findByText('No sounds yet. An admin can add some in community settings.')).toBeInTheDocument();
    expect(screen.queryByRole('combobox')).toBeNull();
  });

  it('without the right to speak, only None is left to pick', async () => {
    serve({ soundId: 's-1', actions: ['READ_SOUNDBOARD_SOUND'] });
    const { user } = open();
    expect(await screen.findByText("You can't use the soundboard in this community, so no sound plays when you join.")).toBeInTheDocument();
    await user.click(await field());
    expect(screen.getAllByRole('option').map((option) => option.textContent)).toEqual(['None', '📣 Airhorn']);
  });

  it('without the right to see the sounds, is not a failure, and the field is off with nothing picked', async () => {
    serve({ actions: [] });
    open();
    expect(await screen.findByText(/You can't use the soundboard/)).toBeInTheDocument();
    expect(await field()).toHaveAttribute('aria-disabled', 'true');
    expect(screen.queryByRole('button', { name: 'Play' })).toBeNull();
  });

  it('lets the server owner pick whatever their roles say', async () => {
    me.role = 'OWNER';
    serve({ actions: RIGHTS });
    open();
    expect(await field()).not.toHaveAttribute('aria-disabled');
  });

  it('shows the load failure with Try again', async () => {
    serve();
    server.use(http.get(ENTRANCE, () => new HttpResponse(null, { status: 500 }), { once: true }));
    const { user } = open();
    expect(await screen.findByText("Couldn't load your entrance sound.")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await field()).toHaveTextContent('None');
  });

  it('closes with Close', async () => {
    serve();
    const onClose = vi.fn();
    const { user } = open(onClose);
    await user.click(await screen.findByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe('entranceState', () => {
  const ready = { loading: false, failed: false, allowed: true, soundCount: 1, soundDeleted: false };
  it('is checked in order: loading, failed, no right, no sounds, deleted, ready', () => {
    expect(entranceState({ ...ready, loading: true, failed: true })).toBe('loading');
    expect(entranceState({ ...ready, failed: true, allowed: false })).toBe('failed');
    expect(entranceState({ ...ready, allowed: false, soundCount: 0 })).toBe('noRight');
    expect(entranceState({ ...ready, soundCount: 0, soundDeleted: true })).toBe('noSounds');
    expect(entranceState({ ...ready, soundDeleted: true })).toBe('deleted');
    expect(entranceState(ready)).toBe('ready');
  });
});
