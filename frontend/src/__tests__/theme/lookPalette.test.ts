import { describe, expect, it } from 'vitest';
import { ACCENT_PRIMARY } from '@semaphore-chat/shared';
import { defaultSettings } from '../../theme/constants';
import { accentNote } from '../../theme/lookPalette';

describe('accentNote', () => {
  it.each(Object.entries(ACCENT_PRIMARY))('says nothing when only the strength changed (%s)', (_name, color) => {
    const look = { base: color, accent: color, tint: 2.5, shade: 'normal' as const };
    const settings = { ...defaultSettings, themed: true, baseColor: color, customDark: look, customLight: look };
    expect(accentNote(settings, 'dark')).toBeNull();
    expect(accentNote(settings, 'light')).toBeNull();
  });
});
