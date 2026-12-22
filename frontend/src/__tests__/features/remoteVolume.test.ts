import { describe, it, expect, beforeEach } from 'vitest';
import { remoteAudioPercent } from '../../features/voice/remoteVolume';
import { setSoundboardMuted, setStoredVolumePercent } from '../../features/voice/volumeStorage';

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
