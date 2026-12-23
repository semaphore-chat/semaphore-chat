/**
 * The voice user menu's server half (`data/voiceUserMenu`): whether this is you,
 * the community MUTE_PARTICIPANT check classic uses, the person's own
 * `canModerate` on top of it, the muted flag from the presence cache, the REST
 * mute call (and a failed one), and opening the profile.
 */
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, renderHook, waitFor } from '@testing-library/react';

const m = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  room: null as unknown,
  muted: new Set<string>(),
  canServerMute: false,
  presence: { users: [] } as { users: Array<{ id: string; canModerate?: boolean }> },
  presenceQuery: vi.fn(),
  openProfile: vi.fn(),
}));

vi.mock('../../contexts/VoiceContext', () => ({
  useVoice: () => m.state,
}));

vi.mock('../../hooks/useRoom', () => ({
  useOptionalRoom: () => ({ room: m.room }),
}));

vi.mock('../../hooks/useServerMutedVoiceUsers', () => ({
  useServerMutedVoiceUsers: () => m.muted,
}));

vi.mock('../../features/roles/useUserPermissions', () => ({
  useCanPerformAction: vi.fn(() => m.canServerMute),
}));

vi.mock('../../contexts/UserProfileContext', () => ({
  useUserProfile: () => ({ openProfile: m.openProfile, closeProfile: vi.fn() }),
}));

vi.mock('../../api-client/@tanstack/react-query.gen', () => ({
  voicePresenceControllerGetChannelPresenceOptions: (options: unknown) => ({
    queryKey: ['test-presence', options],
    queryFn: () => m.presenceQuery(),
  }),
}));

vi.mock('../../api-client/sdk.gen', () => ({
  livekitControllerMuteParticipant: vi.fn(),
  livekitControllerRemoveParticipant: vi.fn(),
}));

vi.mock('../../utils/logger', () => ({
  logger: { error: vi.fn() },
}));

import { livekitControllerMuteParticipant, livekitControllerRemoveParticipant } from '../../api-client/sdk.gen';
import { useCanPerformAction } from '../../features/roles/useUserPermissions';
import { logger } from '../../utils/logger';
import { useVoiceUserMenu } from '../../data/voiceUserMenu';

const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>;
}

function renderMenu(identity = 'u-1', communityId: string | null = 'c-1') {
  return renderHook(() => useVoiceUserMenu(identity, communityId), { wrapper });
}

beforeEach(() => {
  vi.clearAllMocks();
  queryClient.clear();
  m.muted = new Set();
  m.canServerMute = false;
  m.presence = { users: [] };
  m.presenceQuery.mockImplementation(() => Promise.resolve(m.presence));
  m.state = { currentChannelId: 'vc-1' };
  m.room = { localParticipant: { identity: 'me' } };
});

describe('useVoiceUserMenu', () => {
  it('knows whether the menu is for you', async () => {
    const { result } = renderMenu('me');
    expect(result.current.isLocal).toBe(true);
    const other = renderMenu('u-1');
    expect(other.result.current.isLocal).toBe(false);
    await act(async () => {});
  });

  it("asks for the same community MUTE_PARTICIPANT permission classic's menu does", async () => {
    m.canServerMute = true;
    const { result } = renderMenu();
    expect(result.current.canServerMute).toBe(true);
    expect(useCanPerformAction).toHaveBeenCalledWith('COMMUNITY', 'c-1', 'MUTE_PARTICIPANT');
    await act(async () => {});
  });

  it("needs the person's own canModerate as well as the community permission", async () => {
    m.canServerMute = true;
    m.presence = { users: [{ id: 'u-1', canModerate: false }] };
    const { result } = renderMenu();
    await waitFor(() => expect(result.current.canServerMute).toBe(false));

    m.presence = { users: [{ id: 'u-1', canModerate: true }] };
    const allowed = renderMenu();
    await waitFor(() => expect(allowed.result.current.canServerMute).toBe(true));
  });

  // A socket write makes the cached answer look fresh, and it names nobody's canModerate.
  it('reads presence again as the menu opens, once, keeping what it has meanwhile', async () => {
    m.canServerMute = true;
    const fresh = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 30_000 } } });
    fresh.setQueryData(['test-presence', { path: { channelId: 'vc-1' } }], { users: [{ id: 'u-1', canModerate: false }] });
    let answer: (value: unknown) => void = () => undefined;
    m.presenceQuery.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    const { result } = renderHook(() => useVoiceUserMenu('u-1', 'c-1'), {
      wrapper: ({ children }) => <QueryClientProvider client={fresh}>{children}</QueryClientProvider>,
    });
    expect(result.current.canServerMute).toBe(false);
    await act(async () => {});
    expect(m.presenceQuery).toHaveBeenCalledTimes(1);
    await act(async () => answer({ users: [{ id: 'u-1', canModerate: true }] }));
    await waitFor(() => expect(result.current.canServerMute).toBe(true));
    expect(m.presenceQuery).toHaveBeenCalledTimes(1);
  });

  it('treats a missing canModerate as the community check alone', async () => {
    m.canServerMute = true;
    m.presence = { users: [{ id: 'u-1' }] };
    const { result } = renderMenu();
    await waitFor(() => expect(result.current.canServerMute).toBe(true));
  });

  it('takes the muted state from the presence cache', async () => {
    m.muted = new Set(['u-1']);
    const { result } = renderMenu();
    expect(result.current.serverMuted).toBe(true);
    await act(async () => {});
  });

  it('server-mutes and unmutes through the controller on the current channel', async () => {
    vi.mocked(livekitControllerMuteParticipant).mockResolvedValue(undefined as never);
    const { result } = renderMenu();
    let ok = false;
    await act(async () => {
      ok = await result.current.toggleServerMute();
    });
    expect(ok).toBe(true);
    expect(livekitControllerMuteParticipant).toHaveBeenLastCalledWith({
      path: { channelId: 'vc-1' },
      body: { participantIdentity: 'u-1', mute: true },
      throwOnError: true,
    });

    m.muted = new Set(['u-1']);
    const muted = renderMenu();
    await act(async () => {
      await muted.result.current.toggleServerMute();
    });
    expect(livekitControllerMuteParticipant).toHaveBeenLastCalledWith({
      path: { channelId: 'vc-1' },
      body: { participantIdentity: 'u-1', mute: false },
      throwOnError: true,
    });
  });

  it('reports a failed server mute instead of only logging it', async () => {
    vi.mocked(livekitControllerMuteParticipant).mockRejectedValue(new Error('forbidden'));
    const { result } = renderMenu();
    let ok = true;
    await act(async () => {
      ok = await result.current.toggleServerMute();
    });
    expect(ok).toBe(false);
    expect(result.current.muteFailed).toBe(true);
    expect(logger.error).toHaveBeenCalled();
  });

  it('a DM call (no community) offers no server mute and reads no channel presence', async () => {
    m.canServerMute = true;
    m.presence = { users: [{ id: 'u-1', canModerate: true }] };
    const { result } = renderMenu('u-1', null);

    expect(result.current.canServerMute).toBe(false);
    expect(useCanPerformAction).toHaveBeenCalledWith('COMMUNITY', undefined, 'MUTE_PARTICIPANT');
    expect(m.presenceQuery).not.toHaveBeenCalled();

    let ok = true;
    await act(async () => {
      ok = await result.current.toggleServerMute();
    });
    expect(ok).toBe(false);
    expect(livekitControllerMuteParticipant).not.toHaveBeenCalled();
  });

  it('does nothing outside a channel call', async () => {
    m.state = { currentChannelId: null };
    m.room = null;
    const { result } = renderMenu();
    await result.current.toggleServerMute();
    expect(livekitControllerMuteParticipant).not.toHaveBeenCalled();
  });

  it('removes them from your call, and passes a refusal on', async () => {
    vi.mocked(livekitControllerRemoveParticipant).mockResolvedValue(undefined as never);
    const { result } = renderMenu();
    await act(() => result.current.removeFromCall());
    expect(livekitControllerRemoveParticipant).toHaveBeenCalledWith({
      path: { channelId: 'vc-1' },
      body: { participantIdentity: 'u-1' },
      throwOnError: true,
    });

    const refusal = { statusCode: 403, message: 'You can only remove someone you outrank' };
    vi.mocked(livekitControllerRemoveParticipant).mockRejectedValue(refusal);
    await expect(result.current.removeFromCall()).rejects.toBe(refusal);
    expect(logger.error).toHaveBeenCalled();
  });

  it('removes nobody in a DM call', async () => {
    const { result } = renderMenu('u-1', null);
    await expect(result.current.removeFromCall()).rejects.toThrow();
    expect(livekitControllerRemoveParticipant).not.toHaveBeenCalled();
  });

  it('opens their profile', async () => {
    const { result } = renderMenu();
    result.current.openProfile();
    expect(m.openProfile).toHaveBeenCalledWith('u-1');
    await act(async () => {});
  });
});
