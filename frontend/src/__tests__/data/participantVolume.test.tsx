/**
 * The per-person volume hook (`data/participantVolume`): the stored value, a
 * live change applied through the boost manager (the classic storage keys and
 * 0-2.0 floats), "Mute for me" restoring the value before it, the share's own
 * key, and no live application while deafened (the deafen effect owns that).
 */
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { VoiceStateContext, type VoiceState } from '../../contexts/VoiceContext';

const m = vi.hoisted(() => ({
  room: null as unknown,
  participant: null as unknown,
}));

vi.mock('../../hooks/useRoom', () => ({
  useOptionalRoom: () => ({ room: m.room }),
}));

vi.mock('../../hooks/useParticipantTracks', () => ({
  useParticipantTracks: () => ({ participant: m.participant }),
}));

vi.mock('../../features/voice/audioBoostManager', () => ({
  boostKey: (identity: string, source: string) => `${identity}:${source}`,
  audioBoostManager: {
    applyVolume: vi.fn(),
    setDeafened: vi.fn(),
    removeEntry: vi.fn(),
    removeForParticipant: vi.fn(),
    reset: vi.fn(),
    hasBoost: vi.fn(() => false),
  },
}));

import { audioBoostManager } from '../../features/voice/audioBoostManager';
import { useParticipantVolume } from '../../data/participantVolume';

function publications(...entries: Array<[string, unknown]>) {
  return new Map(entries);
}

function participantWith(...entries: Array<[string, unknown]>) {
  return { identity: 'u-1', audioTrackPublications: publications(...entries) };
}

const micTrack = { setVolume: vi.fn(), mediaStream: null };
const shareTrack = { setVolume: vi.fn(), mediaStream: null };

describe('useParticipantVolume', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    m.participant = participantWith(['mic', { track: micTrack, source: 'microphone' }]);
    m.room = {
      localParticipant: { identity: 'me' },
      remoteParticipants: new Map([['u-1', m.participant]]),
    };
  });

  afterEach(() => {
    localStorage.clear();
  });

  it('reads the stored mic volume (0-200) and whether the mic is published', () => {
    localStorage.setItem('voiceUserVolume:u-1', '1.5');
    const { result } = renderHook(() => useParticipantVolume('u-1', 'voice'));
    expect(result.current.percent).toBe(150);
    expect(result.current.muted).toBe(false);
    expect(result.current.hasTrack).toBe(true);
  });

  it('stores and applies a change under the classic key and boost key', () => {
    const { result } = renderHook(() => useParticipantVolume('u-1', 'voice'));
    act(() => result.current.setPercent(50));
    expect(localStorage.getItem('voiceUserVolume:u-1')).toBe('0.5');
    // The restore value is kept beside it, so classic's menus keep it current too.
    expect(localStorage.getItem('voiceUserVolume:u-1:last')).toBe('0.5');
    expect(audioBoostManager.applyVolume).toHaveBeenCalledWith(micTrack, 'u-1:microphone', 50);
  });

  it('mutes to 0 and restores the value before the mute', () => {
    const { result } = renderHook(() => useParticipantVolume('u-1', 'voice'));
    act(() => result.current.setPercent(60));
    act(() => result.current.toggleMuted());
    expect(result.current.percent).toBe(0);
    expect(result.current.muted).toBe(true);
    expect(localStorage.getItem('voiceUserVolume:u-1')).toBe('0');
    act(() => result.current.toggleMuted());
    expect(result.current.percent).toBe(60);
    expect(localStorage.getItem('voiceUserVolume:u-1')).toBe('0.6');
  });

  it('restores across a reload: a stored 0 remembers the last non-zero value', () => {
    localStorage.setItem('voiceUserVolume:u-1', '0');
    localStorage.setItem('voiceUserVolume:u-1:last', '0.5');
    const { result } = renderHook(() => useParticipantVolume('u-1', 'voice'));
    expect(result.current.percent).toBe(0);
    act(() => result.current.toggleMuted());
    expect(result.current.percent).toBe(50);
    expect(audioBoostManager.applyVolume).toHaveBeenLastCalledWith(micTrack, 'u-1:microphone', 50);
  });

  it("uses the share's own storage prefix and publication", () => {
    m.participant = participantWith(
      ['mic', { track: micTrack, source: 'microphone' }],
      ['share-audio', { track: shareTrack, source: 'screen_share_audio' }],
    );
    m.room = {
      localParticipant: { identity: 'me' },
      remoteParticipants: new Map([['u-1', m.participant]]),
    };
    const { result } = renderHook(() => useParticipantVolume('u-1', 'share'));
    expect(result.current.hasTrack).toBe(true);
    act(() => result.current.setPercent(30));
    expect(localStorage.getItem('voiceScreenShareVolume:u-1')).toBe('0.3');
    expect(audioBoostManager.applyVolume).toHaveBeenCalledWith(shareTrack, 'u-1:screen_share_audio', 30);
  });

  it('keeps two controls for the same person in sync', () => {
    const menu = renderHook(() => useParticipantVolume('u-1', 'voice'));
    const other = renderHook(() => useParticipantVolume('u-1', 'voice'));
    act(() => menu.result.current.setPercent(40));
    expect(other.result.current.percent).toBe(40);
    expect(other.result.current.muted).toBe(false);
  });

  it("rereads storage when the person changes", () => {
    localStorage.setItem('voiceUserVolume:u-2', '0.7');
    const { result, rerender } = renderHook(
      ({ id }: { id: string }) => useParticipantVolume(id, 'voice'),
      { initialProps: { id: 'u-1' } },
    );
    expect(result.current.percent).toBe(100);
    rerender({ id: 'u-2' });
    expect(result.current.percent).toBe(70);
  });

  it('has no track when they publish nothing for that source', () => {
    const { result } = renderHook(() => useParticipantVolume('u-1', 'share'));
    expect(result.current.hasTrack).toBe(false);
  });

  it('writes the value but does not apply it while deafened', () => {
    const wrapper = ({ children }: { children: ReactNode }) => (
      <VoiceStateContext.Provider value={{ isDeafened: true } as VoiceState}>{children}</VoiceStateContext.Provider>
    );
    const { result } = renderHook(() => useParticipantVolume('u-1', 'voice'), { wrapper });
    act(() => result.current.setPercent(40));
    expect(localStorage.getItem('voiceUserVolume:u-1')).toBe('0.4');
    expect(audioBoostManager.applyVolume).not.toHaveBeenCalled();
  });
});
