import { describe, expect, it } from 'vitest';
import { derivePalette } from '../../theme/derive/derivePalette';
import { contrastRatio, parseHex } from '../../theme/derive/oklch';
import { mix } from '../../kit/theme/mix';
import { NOTE_PULSE_MIN } from '../../kit/display/absentNote';

describe('the pulsing "Calling…" note', () => {
  for (const mode of ['dark', 'light'] as const) {
    it(`keeps 4.5:1 at its lowest opacity on the tile fill in ${mode}`, () => {
      const palette = derivePalette('#8E75FF', mode, 'minimal');
      // The tile's frame is `fill` or `surface`, depending on the layer it sits on.
      for (const under of [palette.fill, palette.surface]) {
        const seen = mix(palette.textSecondary, under, NOTE_PULSE_MIN);
        expect(contrastRatio(parseHex(seen), parseHex(under))).toBeGreaterThanOrEqual(4.5);
      }
    });
  }
});
