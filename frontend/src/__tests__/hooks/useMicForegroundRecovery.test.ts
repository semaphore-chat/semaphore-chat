import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import type { Room } from 'livekit-client';
import { MIC_RESTARTED_MESSAGE, MIC_RESTART_FAILED_MESSAGE, useMicForegroundRecovery } from '../../hooks/useMicForegroundRecovery';
import { setCallMicMuted } from '../../features/voice/callMic';

const notice = vi.hoisted(() => vi.fn());
vi.mock('../../contexts/noticeChannel', () => ({ showNotice: notice }));
vi.mock('livekit-client', () => ({ Track: { Source: { Microphone: 'microphone' } } }));

function fakeRoom({ readyState = 'live', muted = false, isMuted = false, published = true } = {}) {
  const track = { mediaStreamTrack: { readyState, muted }, restartTrack: vi.fn(() => Promise.resolve()) };
  const publication = published ? { isMuted, track } : undefined;
  return { track, room: { localParticipant: { getTrackPublication: () => publication } } as unknown as Room };
}

async function comeBack() {
  await act(async () => {
    document.dispatchEvent(new Event('visibilitychange'));
  });
}

beforeEach(() => {
  notice.mockClear();
  setCallMicMuted(false);
});
afterEach(() => setCallMicMuted(false));

describe('useMicForegroundRecovery', () => {
  it.each([
    ['ended', { readyState: 'ended' }],
    ['muted by the system', { muted: true }],
  ])('restarts a microphone that %s, and says so once', async (_name, state) => {
    const { room, track } = fakeRoom(state);
    renderHook(() => useMicForegroundRecovery(room, false));
    await comeBack();
    expect(track.restartTrack).toHaveBeenCalledTimes(1);
    expect(notice).toHaveBeenCalledWith(MIC_RESTARTED_MESSAGE, 'info');
  });

  it('leaves a working microphone alone', async () => {
    const { room, track } = fakeRoom();
    renderHook(() => useMicForegroundRecovery(room, false));
    await comeBack();
    expect(track.restartTrack).not.toHaveBeenCalled();
    expect(notice).not.toHaveBeenCalled();
  });

  it.each([
    ['muted by them', { readyState: 'ended', isMuted: true }, false, false],
    ['meant to be off', { readyState: 'ended' }, true, false],
    ['deafened', { readyState: 'ended' }, false, true],
    ['never started', { published: false }, false, false],
  ] as const)('never turns a microphone on: %s', async (_name, state, callMuted, deafened) => {
    const { room, track } = fakeRoom(state);
    setCallMicMuted(callMuted);
    renderHook(() => useMicForegroundRecovery(room, deafened));
    await comeBack();
    expect(track.restartTrack).not.toHaveBeenCalled();
  });

  it('says what to do when the restart fails', async () => {
    const { room, track } = fakeRoom({ readyState: 'ended' });
    track.restartTrack.mockRejectedValue(new Error('busy'));
    renderHook(() => useMicForegroundRecovery(room, false));
    await comeBack();
    expect(notice).toHaveBeenCalledWith(MIC_RESTART_FAILED_MESSAGE, 'warning');
  });
});
