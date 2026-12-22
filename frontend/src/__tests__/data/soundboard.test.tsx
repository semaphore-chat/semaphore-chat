/**
 * The soundboard's data hook (`data/soundboard`): the community's list is fetched only while the board is open,
 * mapped to the board's shape, and played through the voice connection; a failed play is logged, not thrown.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, waitFor, act } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const voice = vi.hoisted(() => ({ playSoundboard: vi.fn() }));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ actions: { playSoundboard: voice.playSoundboard } }),
}));
vi.mock('../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import { useSoundboard, soundboardAvailable } from '../../data/soundboard';
import { logger } from '../../utils/logger';

const BASE = 'http://localhost:3000';
const SOUNDS = [
  { id: 's-1', communityId: 'c-1', name: 'Airhorn', emoji: '📣', fileId: 'f-1', createdBy: null, createdAt: '2026-01-01T00:00:00Z' },
  { id: 's-2', communityId: 'c-1', name: 'Bruh', emoji: null, fileId: 'f-2', createdBy: null, createdAt: '2026-01-01T00:00:00Z' },
];

function setup() {
  const queryClient = createTestQueryClient();
  const wrapper = createTestWrapper({ queryClient });
  return { queryClient, wrapper };
}

beforeEach(() => {
  vi.clearAllMocks();
  voice.playSoundboard.mockResolvedValue(undefined);
});

describe('soundboardAvailable', () => {
  it('is a community channel call: the call bar model or the voice state says so', () => {
    const model = {
      place: { kind: 'channel' as const, name: 'Squad Up', channelId: 'vc-1', communityId: 'c-1' },
      phase: 'connected' as const,
    };
    expect(soundboardAvailable(model)).toBe(true);
    expect(soundboardAvailable({ ...model, place: { kind: 'dm' as const, name: 'aiko', dmGroupId: 'dm-1' } })).toBe(false);
    expect(soundboardAvailable({ isConnected: true, communityId: 'c-1' })).toBe(true);
    expect(soundboardAvailable({ isConnected: false, communityId: 'c-1' })).toBe(false);
    expect(soundboardAvailable({ isConnected: true, communityId: null })).toBe(false);
    expect(soundboardAvailable(null)).toBe(false);
  });
});

describe('useSoundboard', () => {
  it('fetches nothing while closed', async () => {
    let requests = 0;
    server.use(
      http.get(`${BASE}/api/soundboard/community/c-1`, () => {
        requests += 1;
        return HttpResponse.json(SOUNDS);
      }),
    );
    const { wrapper } = setup();
    const { result } = renderHook(() => useSoundboard('c-1', false), { wrapper });
    expect(result.current.status).toBe('idle');
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(requests).toBe(0);
    expect(result.current.sounds).toEqual([]);
  });

  it('lists the community sounds while open and plays one through the voice connection', async () => {
    server.use(http.get(`${BASE}/api/soundboard/community/c-1`, () => HttpResponse.json(SOUNDS)));
    const { wrapper } = setup();
    const { result } = renderHook(() => useSoundboard('c-1', true), { wrapper });
    expect(result.current.status).toBe('loading');
    await waitFor(() => expect(result.current.status).toBe('ready'));
    expect(result.current.sounds).toEqual([
      { id: 's-1', fileId: 'f-1', name: 'Airhorn', emoji: '📣' },
      { id: 's-2', fileId: 'f-2', name: 'Bruh', emoji: null },
    ]);

    act(() => result.current.play({ id: 's-1', fileId: 'f-1' }));
    expect(voice.playSoundboard).toHaveBeenCalledWith({ id: 's-1', fileId: 'f-1' });
  });

  it('trims a blank emoji to null', async () => {
    server.use(
      http.get(`${BASE}/api/soundboard/community/c-1`, () => HttpResponse.json([{ ...SOUNDS[0], emoji: '  ' }])),
    );
    const { wrapper } = setup();
    const { result } = renderHook(() => useSoundboard('c-1', true), { wrapper });
    await waitFor(() => expect(result.current.status).toBe('ready'));
    expect(result.current.sounds[0]?.emoji).toBeNull();
  });

  it('logs a failed play instead of throwing', async () => {
    server.use(http.get(`${BASE}/api/soundboard/community/c-1`, () => HttpResponse.json(SOUNDS)));
    voice.playSoundboard.mockRejectedValue(new Error('no room'));
    const { wrapper } = setup();
    const { result } = renderHook(() => useSoundboard('c-1', true), { wrapper });
    await waitFor(() => expect(result.current.status).toBe('ready'));

    act(() => result.current.play({ id: 's-1', fileId: 'f-1' }));
    await waitFor(() => expect(logger.error).toHaveBeenCalledWith('[Soundboard] Failed to play sound', expect.any(Error)));
  });

  it('reports an error with a retry that lists the sounds again', async () => {
    let fails = true;
    server.use(
      http.get(`${BASE}/api/soundboard/community/c-1`, () =>
        fails ? HttpResponse.json({ message: 'nope' }, { status: 500 }) : HttpResponse.json(SOUNDS),
      ),
    );
    const { wrapper } = setup();
    const { result } = renderHook(() => useSoundboard('c-1', true), { wrapper });
    await waitFor(() => expect(result.current.status).toBe('error'));

    fails = false;
    act(() => result.current.retry());
    await waitFor(() => expect(result.current.status).toBe('ready'));
    expect(result.current.sounds).toHaveLength(2);
  });

  it('stays idle without a community', async () => {
    const { wrapper } = setup();
    const { result } = renderHook(() => useSoundboard(null, true), { wrapper });
    expect(result.current.status).toBe('idle');
  });
});
