import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook } from '@testing-library/react';
import fixture from '../../../../shared/fixtures/electron-handover.json';
import {
  buildNativeBlock,
  withNativeBlock,
  MAX_VOLUME_ENTRIES,
} from '../../../electron/native-handover';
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
  it('writes the shared fixture for that profile, keeping other settings', () => {
    seedStorage();
    const written = withNativeBlock({ closeToTray: false }, collectNativeHandover());
    // The same file native/crates/semaphore-app/src/electron_import.rs reads in its tests.
    expect(written).toEqual(fixture);
    expect(withNativeBlock({ closeToTray: true, later: 1 }, {})).toEqual({
      closeToTray: true,
      later: 1,
      native: { version: 1 },
    });
  });

  it('never puts a token, a password or anything of the session in the file', () => {
    seedStorage();
    // What the renderer collects, and a hostile renderer stuffing secrets everywhere.
    const hostile = {
      refreshToken: SECRET,
      accessToken: SECRET,
      password: SECRET,
      server: {
        url: `https://user:${SECRET}@chat.example.org`,
        token: SECRET,
      },
      userVolumes: { [SECRET]: 50, [ALICE]: SECRET },
      screenShareVolumes: SECRET,
      voice: { refreshToken: SECRET, inputMode: SECRET, pushToTalkKey: SECRET },
    };
    const inUrl = [
      `https://chat.example.org/?token=${SECRET}`,
      `https://chat.example.org/#${SECRET}`,
      `https://chat.example.org/${SECRET}`,
      `https://${SECRET}@chat.example.org`,
    ].map((url) => ({ server: { url } }));
    for (const input of [collectNativeHandover(), hostile, ...inUrl]) {
      const file = JSON.stringify(withNativeBlock({ closeToTray: true }, input));
      expect(file).not.toContain('SECRET');
      expect(file.toLowerCase()).not.toMatch(/token|password/);
    }
  });

  it.each([
    'file:///etc/passwd',
    'semaphore://chat.example.org',
    'javascript:alert(1)',
    'chat.example.org',
    'https://me@chat.example.org',
    'https://chat.example.org/sub',
    42,
    `https://${'a'.repeat(3000)}.example`,
  ])('leaves out the server address %s', (url) => {
    expect(buildNativeBlock({ server: { url, name: 'Home' } })).toEqual({ version: 1 });
  });

  it('drops each bad field alone', () => {
    expect(
      buildNativeBlock({
        server: { url: 'http://192.168.1.4:3000/', name: 7 },
        userVolumes: { [ALICE]: 201, [BOB]: 80, x: -1, y: 1.5, z: '50' },
        screenShareVolumes: [1],
        voice: {
          echoCancellation: 'yes',
          noiseSuppression: false,
          inputMode: 'always',
          voiceActivityThreshold: 101,
          pushToTalkKey: 'Space',
          micQuality: 'lossless',
        },
      }),
    ).toEqual({
      version: 1,
      server: { url: 'http://192.168.1.4:3000' },
      userVolumes: { [BOB]: 80 },
      voice: { noiseSuppression: false, pushToTalkKey: 'Space' },
    });
  });

  it.each([null, 'text', 3, []])('keeps the file as it is for %s', (input) => {
    expect(withNativeBlock({ closeToTray: true }, input)).toEqual({ closeToTray: true });
  });

  it('stays small enough for native to read', () => {
    const many = Object.fromEntries(
      Array.from({ length: 1000 }, (_, i) => [`${'u'.repeat(60)}${i}`, 200]),
    );
    const file = JSON.stringify(
      withNativeBlock({}, { userVolumes: many, screenShareVolumes: many }),
      null,
      2,
    );
    expect(Object.keys(buildNativeBlock({ userVolumes: many })!.userVolumes!)).toHaveLength(
      MAX_VOLUME_ENTRIES,
    );
    expect(file.length).toBeLessThan(64 * 1024);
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
    expect(buildNativeBlock(collectNativeHandover())!.server?.name).toBe(expected);
  });

  it('cuts a long name between characters, not inside one', () => {
    const name = `${'a'.repeat(99)}\u{1F600}tail`;
    const block = buildNativeBlock({ server: { url: 'https://chat.example.org', name } });
    expect(block!.server!.name).toBe(`${'a'.repeat(99)}\u{1F600}`);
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
