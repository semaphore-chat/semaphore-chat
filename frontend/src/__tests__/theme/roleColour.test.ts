import { it, expect } from 'vitest';
import { derivePalette } from '../../theme/derive/derivePalette';
import { contrastRatio, parseHex } from '../../theme/derive/oklch';
import { roleColour } from '../../theme/derive/roleColour';
import { roleColourVectors } from '../../theme/generated/roleColourVectors';

it('reproduces every shared vector, each readable on ground, surface and fill', () => {
  expect(roleColourVectors).toHaveLength(36);
  for (const v of roleColourVectors) {
    const palette = derivePalette(v.base, v.mode, v.intensity);
    const entries = Object.entries(v.colours);
    expect(entries).toHaveLength(20);
    for (const [stored, want] of entries) {
      const got = roleColour(stored, palette, v.mode);
      expect(got, `${stored} on ${v.base} ${v.mode} ${v.intensity}`).toBe(want);
      for (const under of [palette.ground, palette.surface, palette.fill]) {
        expect(contrastRatio(parseHex(want), parseHex(under))).toBeGreaterThanOrEqual(4.5);
      }
    }
  }
});

it('gives nothing for anything but #rrggbb', () => {
  const palette = derivePalette('#8E75FF', 'dark', 'minimal');
  for (const bad of [null, undefined, '', '#fff', 'red', '#12345g', '#8E75FF00', '8E75FF', ' #8E75FF']) {
    expect(roleColour(bad, palette, 'dark'), String(bad)).toBeNull();
  }
});
