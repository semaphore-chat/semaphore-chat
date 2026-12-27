/**
 * The "Entrance sound" dialog (`shell/lounge/pieces/community/EntranceSoundDialog`) connected to the real data hook
 * on MSW: what each state shows, saving at once and going back when the server refuses.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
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
vi.mock('../../../contexts/VoiceContext', () => ({ useVoice: () => ({ selectedAudioOutputId: 'headset' }) }));
const players = vi.hoisted(() => [] as Array<Record<'setOutput' | 'setSink' | 'resume' | 'load' | 'start' | 'dispose', ReturnType<typeof import('vitest').vi.fn>>>);
vi.mock('../../../features/voice/soundEventPlayer', () => ({
  SoundEventPlayer: class {
    setOutput = vi.fn();
    setSink = vi.fn();
    resume = vi.fn(() => Promise.resolve(true));
    load = vi.fn((fileId: string) => Promise.resolve(`clip:${fileId}`));
    start = vi.fn();
    dispose = vi.fn();
    constructor() {
      players.push(this);
    }
  },
}));

import { EntranceSoundDialog } from '../../../shell/lounge/pieces/community/EntranceSoundDialog';
import { entranceState } from '../../../data/entranceSound';
import { rolesControllerGetMyRolesForCommunityQueryKey } from '../../../api-client/@tanstack/react-query.gen';

const BASE = 'http://localhost:3000';
const ENTRANCE = `${BASE}/api/soundboard/community/c-1/entrance`;
const NOTE = 'Plays for everyone when you join a voice channel in Couch Co-op. Up to 6 seconds.';
const SOUNDS = [
  { id: 's-1', communityId: 'c-1', name: 'Airhorn', emoji: '📣', fileId: 'f-1' },
  { id: 's-2', communityId: 'c-1', name: 'Oof', emoji: null, fileId: 'f-2' },
];
const RIGHTS = ['READ_SOUNDBOARD_SOUND', 'SPEAK'];
const SAVE_FAILED = "Couldn't save your entrance sound. Try again.";

let puts: unknown[] = [];

function serve({
  soundId = null as string | null,
  soundDeleted = false,
  sounds = SOUNDS,
  actions = RIGHTS,
  /** An owner lists the sounds whatever the roles say. */
  mayList = false,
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
      mayList || actions.includes('READ_SOUNDBOARD_SOUND') ? HttpResponse.json(sounds) : new HttpResponse(null, { status: 403 }),
    ),
    http.get(`${BASE}/api/roles/my/community/c-1`, () => HttpResponse.json({ roles: [{ id: 'r', actions }] })),
  );
}

function open(onClose = vi.fn()) {
  const queryClient = createTestQueryClient();
  const dialog = (shown: boolean) => (
    <QueryClientProvider client={queryClient}>
      <EntranceSoundDialog communityId="c-1" open={shown} onClose={onClose} />
    </QueryClientProvider>
  );
  const rendered = renderWithKit(dialog(true));
  return { ...rendered, queryClient, close: () => rendered.rerender(dialog(false)) };
}

/** PUTs answered one at a time, in order, each when told to: `ok` saves, else 500. */
function heldPuts(stored: string | null) {
  const answers: Array<(ok: boolean) => void> = [];
  let value = stored;
  server.use(
    http.get(ENTRANCE, () => HttpResponse.json({ communityId: 'c-1', soundId: value, soundDeleted: false })),
    http.put(ENTRANCE, async ({ request }) => {
      const { soundId } = (await request.json()) as { soundId: string | null };
      puts.push({ soundId });
      const ok = await new Promise<boolean>((resolve) => answers.push(resolve));
      if (!ok) return new HttpResponse(null, { status: 500 });
      value = soundId;
      return HttpResponse.json({ communityId: 'c-1', soundId, soundDeleted: false });
    }),
  );
  return async (ok: boolean) => {
    await waitFor(() => expect(answers.length).toBeGreaterThan(0));
    answers.shift()!(ok);
  };
}

const field = () => screen.findByRole('combobox', { name: 'Entrance sound' });

async function pick(user: ReturnType<typeof open>['user'], name: string) {
  await user.click(await field());
  await user.click(within(await screen.findByRole('listbox')).getByRole('option', { name }));
}

beforeEach(() => {
  puts = [];
  me.role = 'USER';
  players.length = 0;
  localStorage.clear();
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

  it('shows a pick before the server answers, and goes back when it refuses, without the refetch', async () => {
    serve({ soundId: 's-2' });
    const answer = heldPuts('s-2');
    const { user } = open();
    await waitFor(async () => expect(await field()).toHaveTextContent('Oof'));
    await pick(user, '📣 Airhorn');
    expect(await field()).toHaveTextContent('Airhorn');
    server.use(http.get(ENTRANCE, () => new Promise<never>(() => {})));
    await answer(false);
    expect(await screen.findByText(SAVE_FAILED)).toBeInTheDocument();
    expect(await field()).toHaveTextContent('Oof');
  });

  it.each([
    { name: 'the first pick fails', answers: [false, true], ends: 'Oof', error: false },
    { name: 'the last pick fails', answers: [true, false], ends: 'Airhorn', error: true },
    { name: 'both fail', answers: [false, false], ends: 'None', error: true },
  ])('two quick picks, $name: ends at what the server has', async ({ answers, ends, error }) => {
    serve();
    const answer = heldPuts(null);
    const { user } = open();
    await pick(user, '📣 Airhorn');
    await pick(user, 'Oof');
    // No refetch to repair it.
    server.use(http.get(ENTRANCE, () => new Promise<never>(() => {})));
    for (const ok of answers) await answer(ok);
    await waitFor(() => expect(puts).toHaveLength(2));
    await waitFor(async () => expect(await field()).toHaveTextContent(ends));
    if (error) expect(await screen.findByText(SAVE_FAILED)).toBeInTheDocument();
    else expect(screen.queryByText(SAVE_FAILED)).toBeNull();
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
    serve({ actions: [], mayList: true });
    open();
    expect(await field()).not.toHaveAttribute('aria-disabled');
  });

  it('loads the sounds when the right comes back while open', async () => {
    serve({ actions: [] });
    const { user, queryClient } = open();
    expect(await screen.findByText(/You can't use the soundboard/)).toBeInTheDocument();
    serve();
    await queryClient.invalidateQueries({ queryKey: rolesControllerGetMyRolesForCommunityQueryKey({ path: { communityId: 'c-1' } }) });
    expect(await screen.findByText(NOTE)).toBeInTheDocument();
    expect(screen.queryByText("Couldn't load your entrance sound.")).toBeNull();
    await pick(user, '📣 Airhorn');
    await waitFor(() => expect(puts).toEqual([{ soundId: 's-1' }]));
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

describe('the preview', () => {
  const play = async (user: ReturnType<typeof open>['user']) => user.click(await screen.findByRole('button', { name: 'Play' }));
  const started = () => waitFor(() => expect(players[players.length - 1]?.start).toHaveBeenCalled());

  it('plays the picked file on the chosen speaker at the soundboard volume, and Stop stops it', async () => {
    localStorage.setItem('semaphore_voice_settings', JSON.stringify({ soundboardVolume: 40 }));
    serve({ soundId: 's-1' });
    const { user } = open();
    await play(user);
    await started();
    expect(players[0].setOutput).toHaveBeenCalledWith(40, false);
    expect(players[0].setSink).toHaveBeenCalledWith('headset');
    expect(players[0].load).toHaveBeenCalledWith('f-1');
    await user.click(screen.getByRole('button', { name: 'Stop' }));
    expect(players[0].dispose).toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
  });

  it('stops after 6 s', async () => {
    serve({ soundId: 's-1' });
    const { user } = open();
    await field();
    const spy = vi.spyOn(window, 'setTimeout');
    await play(user);
    await started();
    const cut = spy.mock.calls.find(([, ms]) => ms === 6_000);
    spy.mockRestore();
    expect(players[0].dispose).not.toHaveBeenCalled();
    act(() => (cut![0] as () => void)());
    expect(players[0].dispose).toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
  });

  it('stops on another pick', async () => {
    serve({ soundId: 's-1' });
    const { user } = open();
    await play(user);
    await started();
    await pick(user, 'Oof');
    await waitFor(() => expect(players[0].dispose).toHaveBeenCalled());
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
  });

  it('stops when the dialog closes', async () => {
    serve({ soundId: 's-1' });
    const { user, close } = open();
    await play(user);
    await started();
    close();
    await waitFor(() => expect(players[0].dispose).toHaveBeenCalled());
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
