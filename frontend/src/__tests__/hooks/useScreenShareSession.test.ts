/**
 * What a screen share does to the call, whatever is on screen (design F6).
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import React from 'react';
import { renderHook } from '@testing-library/react';

let mockAudioFailed = false;
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: vi.fn(() => ({
    state: { isConnected: true, screenShareAudioFailed: mockAudioFailed },
  })),
}));

const mockPlaySound = vi.fn();
vi.mock('../../hooks/useSound', () => ({
  playSound: (...args: unknown[]) => mockPlaySound(...args),
  Sounds: { error: 'error' },
}));

import { useScreenShareSession, SCREEN_SHARE_AUDIO_FAILED_MESSAGE } from '../../hooks/useScreenShareSession';
import { NotificationContext } from '../../contexts/NotificationContext';

const showNotification = vi.fn();
const withNotifications = ({ children }: { children: React.ReactNode }) =>
  React.createElement(NotificationContext.Provider, { value: { showNotification } }, children);

describe('useScreenShareSession', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockAudioFailed = false;
  });

  it('says once, with the error sound, that the share has no audio', () => {
    const { rerender } = renderHook(() => useScreenShareSession(), { wrapper: withNotifications });
    expect(showNotification).not.toHaveBeenCalled();

    mockAudioFailed = true;
    rerender();
    rerender();

    expect(showNotification).toHaveBeenCalledTimes(1);
    expect(showNotification).toHaveBeenCalledWith(SCREEN_SHARE_AUDIO_FAILED_MESSAGE, 'warning');
    expect(mockPlaySound).toHaveBeenCalledWith('error');
  });

  it('says it again for the next failed share', () => {
    mockAudioFailed = true;
    const { rerender } = renderHook(() => useScreenShareSession(), { wrapper: withNotifications });
    mockAudioFailed = false;
    rerender();
    mockAudioFailed = true;
    rerender();

    expect(showNotification).toHaveBeenCalledTimes(2);
  });

  it('runs outside a NotificationProvider (the sound still plays)', () => {
    const { rerender } = renderHook(() => useScreenShareSession());
    mockAudioFailed = true;
    expect(() => rerender()).not.toThrow();
    expect(mockPlaySound).toHaveBeenCalledWith('error');
  });
});
