/**
 * The stage's soundboard (`RoomSoundboard`): the kit's labelled picker over the community's sounds, its loading,
 * empty and error faces (with Try again), a pick playing without closing the board, and the connected wrapper
 * reading the data hook.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';

const m = vi.hoisted(() => ({ useSoundboard: vi.fn() }));
vi.mock('../../../data/soundboard', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../data/soundboard')>()),
  useSoundboard: m.useSoundboard,
}));

import { RoomSoundboard, RoomSoundboardView } from '../../../shell/lounge/screens/room/RoomSoundboard';
import type { SoundboardSound, SoundboardStatus } from '../../../data/soundboard';
import { renderWithKit } from '../../test-utils/renderWithKit';

const sound = (index: number, name = `Sound ${index + 1}`): SoundboardSound => ({
  id: `s-${index}`,
  fileId: `f-${index}`,
  name,
  emoji: index % 2 === 0 ? '📣' : null,
});

const SOUNDS = [sound(0, 'Airhorn'), sound(1, 'Bruh')];

function view(status: SoundboardStatus, sounds: SoundboardSound[] = []) {
  const play = vi.fn();
  const retry = vi.fn();
  const result = renderWithKit(<RoomSoundboardView status={status} sounds={sounds} play={play} retry={retry} />);
  return { ...result, play, retry };
}

beforeEach(() => {
  vi.clearAllMocks();
});

describe('RoomSoundboardView', () => {
  it('is the kit LoadState: a named, busy region while the sounds load', () => {
    view('loading');
    const region = screen.getByRole('group', { name: 'Soundboard' });
    expect(region).toHaveAttribute('aria-busy', 'true');
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('says how to add sounds when the community has none', () => {
    view('ready', []);
    expect(screen.getByText('No sounds yet. An admin can add some in community settings.')).toBeInTheDocument();
  });

  it('shows the error with Try again, which retries', async () => {
    const { retry, user } = view('error');
    expect(screen.getByText("Couldn't load the soundboard")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(retry).toHaveBeenCalledTimes(1);
  });

  it('lists every sound by name and plays it without closing', async () => {
    const { play, user } = view('ready', SOUNDS);
    const airhorn = screen.getByRole('button', { name: 'Airhorn' });
    expect(screen.getByRole('button', { name: 'Bruh' })).toBeInTheDocument();
    // No emoji: the speaker glyph, with the name under it.
    expect(screen.getByRole('button', { name: 'Bruh' }).textContent).toContain('🔊');
    await user.click(airhorn);
    expect(play).toHaveBeenCalledWith('f-0');
    // Picking leaves the board open, so a second clip is one press away.
    expect(screen.getByRole('group', { name: 'Sounds' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Airhorn' })).toBeInTheDocument();
  });

  it('shows the speaker glyph for a blank emoji', () => {
    view('ready', [{ id: 's-1', fileId: 'f-1', name: 'Airhorn', emoji: '' }]);
    expect(screen.getByRole('button', { name: 'Airhorn' }).textContent).toContain('🔊');
  });

  it('keeps two sounds that share a file: both render and play it', async () => {
    const { play, user } = view('ready', [
      { id: 's-1', fileId: 'f-1', name: 'Airhorn', emoji: null },
      { id: 's-2', fileId: 'f-1', name: 'Big airhorn', emoji: null },
    ]);
    await user.click(screen.getByRole('button', { name: 'Airhorn' }));
    await user.click(screen.getByRole('button', { name: 'Big airhorn' }));
    expect(play).toHaveBeenNthCalledWith(1, 'f-1');
    expect(play).toHaveBeenNthCalledWith(2, 'f-1');
  });

  it('holds many sounds and long names (the cell ellipsises, its name is whole)', async () => {
    const many = Array.from({ length: 30 }, (_, index) => sound(index));
    many[3] = sound(3, 'The extremely long airhorn sound from the Friday night raid');
    const { user, play } = view('ready', many);
    expect(screen.getAllByRole('button')).toHaveLength(30);
    const long = screen.getByRole('button', { name: 'The extremely long airhorn sound from the Friday night raid' });
    await user.click(long);
    expect(play).toHaveBeenCalledWith('f-3');
  });

  it('is idle before it opens (nothing to play yet)', () => {
    view('idle');
    expect(screen.getByRole('group', { name: 'Soundboard' })).toHaveAttribute('aria-busy', 'true');
  });
});

describe('RoomSoundboard', () => {
  it('reads the community sounds while open', async () => {
    m.useSoundboard.mockReturnValue({ status: 'ready', sounds: SOUNDS, play: vi.fn(), retry: vi.fn() });
    const { user } = renderWithKit(<RoomSoundboard communityId="c-1" open />);
    expect(m.useSoundboard).toHaveBeenCalledWith('c-1', true);
    await user.click(await screen.findByRole('button', { name: 'Airhorn' }));
    expect(m.useSoundboard.mock.results[0].value.play).toHaveBeenCalledWith('f-0');
    await waitFor(() => expect(screen.getByRole('group', { name: 'Sounds' })).toBeInTheDocument());
  });
});
