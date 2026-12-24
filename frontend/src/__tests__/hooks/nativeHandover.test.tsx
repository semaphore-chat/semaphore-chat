import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook } from '@testing-library/react';
import fixture from '../../../../shared/fixtures/electron-handover.json';
import { collectNativeHandover } from '../../utils/nativeHandover';
import { useNativeHandover } from '../../hooks/useNativeHandover';
import { createElectronWrapper, createFakeElectronAPI } from '../test-utils';

const ALICE = '3f2b8a52-9a0e-4c39-8d2b-1c5a7e0f9b11';
const BOB = '9d1c0e44-52b7-4f0a-a1f3-6b8e2d9c4a70';
const SECRET = 'eyJhbGciOiJIUzI1NiJ9.SECRET-SESSION.c2lnbmF0dXJl';

/** A browser profile as the desktop app leaves it, sign-in included. */
function seedStorage() {
  const entries: Record<string, string> = {
    'semaphore:servers': JSON.stringify([
      { id: 's1', name: 'Home', url: 'https://chat.example.org:8443', isActive: true, token: SECRET },
    ]),
    'semaphore:activeServerId': 's1',
    [`voiceUserVolume:${ALICE}`]: '0',
    [`voiceUserVolume:${ALICE}:last`]: '0.8',
    [`voiceUserVolume:${BOB}`]: '1.65',
    'voiceUserVolume:default-volume': '1',
    [`voiceScreenShareVolume:${ALICE}`]: '0.4',
    semaphore_voice_settings: JSON.stringify({
      inputMode: 'push_to_talk',
      pushToTalkKey: 'KeyV',
      pushToTalkKeyDisplay: 'V',
      voiceActivityThreshold: 22,
      echoCancellation: true,
      noiseSuppression: false,
      autoGainControl: false,
      voiceIsolation: true,
      micQuality: 'music',
      accessToken: SECRET,
    }),
    accessToken: SECRET,
    refreshToken: SECRET,
    password: SECRET,
  };
  for (const [key, value] of Object.entries(entries)) localStorage.setItem(key, value);
}

beforeEach(() => localStorage.clear());

describe('the handover to the native app', () => {
  it('collects what the shared fixture holds for that profile', () => {
    seedStorage();
    // native/crates/semaphore-app/src/electron_import.rs reads this same file in its tests.
    const { version, ...handover } = fixture.native;
    expect(version).toBe(1);
    expect(collectNativeHandover()).toEqual(handover);
  });

  it('collects nothing of the sign-in', () => {
    seedStorage();
    const text = JSON.stringify(collectNativeHandover());
    expect(text).not.toContain('SECRET');
    expect(text.toLowerCase()).not.toMatch(/token|password/);
  });

  it.each([
    ['chat.example.org', 'https://chat.example.org', undefined],
    ['Chat.Example.ORG', 'https://chat.example.org:8443', undefined],
    ['Home', 'https://chat.example.org', 'Home'],
    ['example.org', 'https://chat.example.org', 'example.org'],
  ])('hands over the name %s of %s as %s', (name, url, expected) => {
    localStorage.setItem(
      'semaphore:servers',
      JSON.stringify([{ id: 's1', name, url, isActive: true }]),
    );
    localStorage.setItem('semaphore:activeServerId', 's1');
    expect(collectNativeHandover().server?.name).toBe(expected);
  });

  it('sends no voice settings that were never saved', () => {
    expect(collectNativeHandover()).toEqual({ userVolumes: {}, screenShareVolumes: {} });
  });

  it('saves on start in the desktop app', () => {
    seedStorage();
    const saveNativeHandover = vi.fn().mockResolvedValue(undefined);
    renderHook(() => useNativeHandover(), {
      wrapper: createElectronWrapper(createFakeElectronAPI({ saveNativeHandover })),
    });
    expect(saveNativeHandover).toHaveBeenCalledExactlyOnceWith(collectNativeHandover());
  });
});
