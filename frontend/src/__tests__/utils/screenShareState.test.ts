import { describe, it, expect } from 'vitest';
import { DEFAULT_SCREEN_SHARE_SETTINGS } from '../../utils/screenShareState';

describe('DEFAULT_SCREEN_SHARE_SETTINGS', () => {
  it('has expected default values', () => {
    expect(DEFAULT_SCREEN_SHARE_SETTINGS).toEqual({
      resolution: '1080p',
      fps: 60,
      enableAudio: true,
    });
  });
});
