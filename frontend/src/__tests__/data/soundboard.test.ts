/**
 * The soundboard's board state: why playing is off (and which reason wins when several apply), and Stop.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook } from '@testing-library/react';
import { useSoundboardBoard } from '../../data/soundboard';

const voice = vi.hoisted(() => ({ isDeafened: false, isServerMuted: false, canSpeak: true, stop: vi.fn() }));
vi.mock('../../contexts/VoiceContext', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useVoice: () => ({ isDeafened: voice.isDeafened, isServerMuted: voice.isServerMuted }),
}));
vi.mock('../../hooks/useVoicePublishPermissions', () => ({
  useVoicePublishPermissions: () => ({ canSpeak: voice.canSpeak, speakBlockedReason: 'You may not speak here.' }),
}));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ actions: { stopSoundboard: voice.stop } }),
}));

beforeEach(() => {
  Object.assign(voice, { isDeafened: false, isServerMuted: false, canSpeak: true });
  voice.stop.mockReset();
});

const reason = () => renderHook(() => useSoundboardBoard()).result.current.blockedReason;

describe('useSoundboardBoard', () => {
  it('is not blocked for someone who may speak and hear', () => {
    expect(reason()).toBeNull();
  });

  it.each([
    [{ isServerMuted: true }, "A moderator muted you, so you can't play sounds."],
    [{ canSpeak: false }, 'You may not speak here.'],
    [{ isDeafened: true }, 'Undeafen to play sounds.'],
    // Several at once: the server mute, then the permission, then your own deafen.
    [{ isServerMuted: true, canSpeak: false, isDeafened: true }, "A moderator muted you, so you can't play sounds."],
    [{ canSpeak: false, isDeafened: true }, 'You may not speak here.'],
  ])('says why it is off (%o)', (state, expected) => {
    Object.assign(voice, state);
    expect(reason()).toBe(expected);
  });

  it('stop() stops your playing sound', () => {
    renderHook(() => useSoundboardBoard()).result.current.stop();
    expect(voice.stop).toHaveBeenCalledTimes(1);
  });
});
