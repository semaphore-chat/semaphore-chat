import { describe, it, expect } from 'vitest';
import { getMicPublishDefaults, isMicQuality } from '../../utils/voiceQuality';

describe('getMicPublishDefaults', () => {
  it('high', () => {
    expect(getMicPublishDefaults('high')).toEqual({ audioPreset: { maxBitrate: 96000 }, dtx: true, red: true });
  });
  it('standard', () => {
    expect(getMicPublishDefaults('standard')).toEqual({ audioPreset: { maxBitrate: 48000 }, dtx: true, red: true });
  });
  it('music disables dtx', () => {
    expect(getMicPublishDefaults('music')).toEqual({ audioPreset: { maxBitrate: 128000 }, dtx: false, red: true });
  });
  it("a channel's bitrate replaces the rate and keeps the person's DTX and RED", () => {
    expect(getMicPublishDefaults('music', 64)).toEqual({ audioPreset: { maxBitrate: 64000 }, dtx: false, red: true });
    expect(getMicPublishDefaults('standard', 384)).toEqual({ audioPreset: { maxBitrate: 384000 }, dtx: true, red: true });
    expect(getMicPublishDefaults('standard', null)).toEqual(getMicPublishDefaults('standard'));
  });
  it('falls back to high for unknown values', () => {
    const high = getMicPublishDefaults('high');
    expect(getMicPublishDefaults(undefined)).toEqual(high);
    expect(getMicPublishDefaults('bogus')).toEqual(high);
  });
});

describe('isMicQuality', () => {
  it('accepts known qualities only', () => {
    expect(isMicQuality('standard')).toBe(true);
    expect(isMicQuality('high')).toBe(true);
    expect(isMicQuality('music')).toBe(true);
    expect(isMicQuality('bogus')).toBe(false);
    expect(isMicQuality(undefined)).toBe(false);
    expect(isMicQuality(96000)).toBe(false);
  });
  it('rejects names inherited from Object.prototype', () => {
    for (const name of ['toString', 'constructor', 'hasOwnProperty', '__proto__']) {
      expect(isMicQuality(name)).toBe(false);
    }
    expect(getMicPublishDefaults('toString')).toEqual(getMicPublishDefaults('high'));
  });
});
