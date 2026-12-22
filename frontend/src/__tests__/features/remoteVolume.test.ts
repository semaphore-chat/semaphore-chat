import { vi } from 'vitest';
import { describe, it, expect, beforeEach } from 'vitest';
import { remoteAudioPercent } from '../../features/voice/remoteVolume';
import { applyParticipantVolume, setSoundboardMuted, setStoredVolumePercent } from '../../features/voice/volumeStorage';

const boost = vi.hoisted(() => ({ applyVolume: vi.fn() }));
vi.mock('../../features/voice/audioBoostManager', () => ({
  boostKey: (identity: string, source: string) => `${identity}:${source}`,
  audioBoostManager: boost,
}));

const track = { source: 'unknown', trackName: 'soundboard' };

beforeEach(() => localStorage.clear());

describe('remoteAudioPercent', () => {
  it("scales a soundboard track by the voice volume and the soundboard's own, and mutes it per person", () => {
    setStoredVolumePercent('bo', 'voice', 50);
    localStorage.setItem('semaphore_voice_settings', JSON.stringify({ soundboardVolume: 40 }));
    expect(remoteAudioPercent('bo', track)).toBe(20);
    expect(remoteAudioPercent('bo', { source: 'microphone' })).toBe(50);
    setSoundboardMuted('bo', true);
    expect(remoteAudioPercent('bo', track)).toBe(0);
    expect(remoteAudioPercent('bo', { source: 'microphone' })).toBe(50);
  });

  it('reads an invalid stored volume as 100', () => {
    localStorage.setItem('semaphore_voice_settings', JSON.stringify({ soundboardVolume: 'loud' }));
    expect(remoteAudioPercent('bo', track)).toBe(100);
  });
});

describe('applyParticipantVolume', () => {
  it('scales the soundboard track with the voice volume, unless its soundboard is muted', () => {
    const audio = { setVolume: vi.fn() };
    const publications = new Map([['s', { ...track, track: audio }]]);
    const room = { remoteParticipants: new Map([['bo', { audioTrackPublications: publications }]]) };
    localStorage.setItem('semaphore_voice_settings', JSON.stringify({ soundboardVolume: 40 }));
    applyParticipantVolume(room, 'bo', 'voice', 50);
    expect(boost.applyVolume).toHaveBeenLastCalledWith(audio, 'bo:unknown', 20);
    setSoundboardMuted('bo', true);
    applyParticipantVolume(room, 'bo', 'voice', 50);
    expect(boost.applyVolume).toHaveBeenLastCalledWith(audio, 'bo:unknown', 0);
  });
});
