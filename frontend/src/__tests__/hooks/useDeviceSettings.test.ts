import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { useDeviceSettings } from '../../hooks/useDeviceSettings';
import { DEVICE_PREFERENCES_CHANGED_EVENT } from '../../features/voice/devicePreferencesEvent';
import { getCachedItem, setCachedItem } from '../../utils/storage';

const KEY = 'semaphore_device_preferences';
const prefs = (audioInputDeviceId: string) => ({
  audioInputDeviceId,
  audioOutputDeviceId: 'default',
  videoInputDeviceId: 'default',
});

async function mountWithDeadMic() {
  setCachedItem(KEY, prefs('dead-mic'));
  const hook = renderHook(() => useDeviceSettings());
  await waitFor(() => expect(hook.result.current.isLoading).toBe(false));
  return hook;
}

describe('useDeviceSettings after a call saved another microphone', () => {
  beforeEach(() => {
    localStorage.clear();
    Object.defineProperty(navigator, 'mediaDevices', {
      value: {
        enumerateDevices: vi.fn().mockResolvedValue([]),
        getUserMedia: vi.fn().mockRejectedValue(new Error('no')),
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      },
      configurable: true,
    });
  });

  it('does not save the old microphone back when another setting changes', async () => {
    const { result } = await mountWithDeadMic();
    setCachedItem(KEY, prefs('good-mic'));

    act(() => result.current.setSelectedAudioOutput('speakers'));

    expect(getCachedItem(KEY)).toEqual({ ...prefs('good-mic'), audioOutputDeviceId: 'speakers' });
    expect(result.current.selectedAudioInputId).toBe('good-mic');
  });

  it('shows the saved microphone once the switch says so', async () => {
    const { result } = await mountWithDeadMic();

    act(() => {
      setCachedItem(KEY, prefs('good-mic'));
      window.dispatchEvent(new Event(DEVICE_PREFERENCES_CHANGED_EVENT));
    });

    expect(result.current.selectedAudioInputId).toBe('good-mic');
  });
});
