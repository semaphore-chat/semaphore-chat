/**
 * The voice user menu's server half (`data/voiceUserMenu`): whether this is you,
 * the community MUTE_PARTICIPANT check classic uses, the muted flag from the
 * presence cache, the REST mute call, and opening the profile.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook } from '@testing-library/react';

const m = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  room: null as unknown,
  muted: new Set<string>(),
  canServerMute: false,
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

vi.mock('../../api-client/sdk.gen', () => ({
  livekitControllerMuteParticipant: vi.fn(),
}));

import { livekitControllerMuteParticipant } from '../../api-client/sdk.gen';
import { useCanPerformAction } from '../../features/roles/useUserPermissions';
import { useVoiceUserMenu } from '../../data/voiceUserMenu';

beforeEach(() => {
  vi.clearAllMocks();
  m.muted = new Set();
  m.canServerMute = false;
  m.state = { currentChannelId: 'vc-1' };
  m.room = { localParticipant: { identity: 'me' } };
});

describe('useVoiceUserMenu', () => {
  it('knows whether the menu is for you', () => {
    const { result } = renderHook(() => useVoiceUserMenu('me', 'c-1'));
    expect(result.current.isLocal).toBe(true);
    const other = renderHook(() => useVoiceUserMenu('u-1', 'c-1'));
    expect(other.result.current.isLocal).toBe(false);
  });

  it("asks for the same community MUTE_PARTICIPANT permission classic's menu does", () => {
    m.canServerMute = true;
    const { result } = renderHook(() => useVoiceUserMenu('u-1', 'c-1'));
    expect(result.current.canServerMute).toBe(true);
    expect(useCanPerformAction).toHaveBeenCalledWith('COMMUNITY', 'c-1', 'MUTE_PARTICIPANT');
  });

  it('takes the muted state from the presence cache', () => {
    m.muted = new Set(['u-1']);
    const { result } = renderHook(() => useVoiceUserMenu('u-1', 'c-1'));
    expect(result.current.serverMuted).toBe(true);
  });

  it('server-mutes and unmutes through the controller on the current channel', async () => {
    vi.mocked(livekitControllerMuteParticipant).mockResolvedValue(undefined as never);
    const { result } = renderHook(() => useVoiceUserMenu('u-1', 'c-1'));
    await result.current.toggleServerMute();
    expect(livekitControllerMuteParticipant).toHaveBeenLastCalledWith({
      path: { channelId: 'vc-1' },
      body: { participantIdentity: 'u-1', mute: true },
      throwOnError: true,
    });

    m.muted = new Set(['u-1']);
    const muted = renderHook(() => useVoiceUserMenu('u-1', 'c-1'));
    await muted.result.current.toggleServerMute();
    expect(livekitControllerMuteParticipant).toHaveBeenLastCalledWith({
      path: { channelId: 'vc-1' },
      body: { participantIdentity: 'u-1', mute: false },
      throwOnError: true,
    });
  });

  it('does nothing outside a channel call', async () => {
    m.state = { currentChannelId: null };
    m.room = null;
    const { result } = renderHook(() => useVoiceUserMenu('u-1', 'c-1'));
    await result.current.toggleServerMute();
    expect(livekitControllerMuteParticipant).not.toHaveBeenCalled();
  });

  it('opens their profile', () => {
    const { result } = renderHook(() => useVoiceUserMenu('u-1', 'c-1'));
    result.current.openProfile();
    expect(m.openProfile).toHaveBeenCalledWith('u-1');
  });
});
