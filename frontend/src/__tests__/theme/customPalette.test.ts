import { it, expect } from 'vitest';
import { customTintRange, namedThemes, themeShades } from '@semaphore-chat/shared';
import { colourParams } from '../../theme/generated/colourParams';
import { customColourVectors } from '../../theme/generated/customColourVectors';
import { deriveCustomPalette, derivePalette } from '../../theme/derive/derivePalette';
import type { ColourRole, Palette, ShadeName } from '../../theme/derive/derivePalette';
import { contrastRatio, parseHex } from '../../theme/derive/oklch';

type Rgb = [number, number, number];

it('reproduces every custom-colour vector', () => {
  expect(customColourVectors.length).toBeGreaterThan(200);
  for (const v of customColourVectors) {
    expect(
      deriveCustomPalette(v.base, v.accent, v.mode, v.tint, v.shade),
      `${v.base} ${v.accent} ${v.mode} ${v.tint} ${v.shade}`,
    ).toEqual({ palette: v.roles, accentMoved: v.moved });
  }
});

/** A row the kits tint with the accent: `alpha` of it over the surface. */
function tinted(palette: Palette, alpha: number): Rgb {
  const under = parseHex(palette.surface);
  return parseHex(palette.accent).map((o, i) =>
    Math.floor(under[i] + (o - under[i]) * alpha + 0.5),
  ) as Rgb;
}

/** The promises of `colour_ref.promises`, without a gradient: a custom palette has no frame. */
function broken(palette: Palette): string[] {
  const out: string[] = [];
  const need = (role: ColourRole, under: Rgb, target: number, what: string) => {
    if (contrastRatio(parseHex(palette[role]), under) < target) {
      out.push(`${role} on ${what}`);
    }
  };
  for (const [i, name] of (['ground', 'surface', 'fill'] as const).entries()) {
    const under = parseHex(palette[name]);
    for (const role of ['text', 'textSecondary', 'positive', 'warning', 'danger'] as const) {
      need(role, under, 4.5, name);
    }
    need('accentText', under, colourParams.accentTextContrast, name);
    need('focus', under, 3, name);
    if (i < 2) {
      need('textDim', under, 4.5, name);
      need('accent', under, 3, name);
    }
  }
  need('onAccent', parseHex(palette.accent), 4.5, 'accent');
  need('onDanger', parseHex(palette.danger), 4.5, 'danger');
  need('onPositive', parseHex(palette.positive), 4.5, 'positive');
  for (const role of ['text', 'textSecondary'] as const) {
    need(role, tinted(palette, 0.08), 4.5, 'a mention');
    need(role, tinted(palette, 0.16), 4.5, 'a highlight');
  }
  return out;
}

it('keeps every promise whatever the look is', () => {
  // mulberry32, seeded: the same looks on every run.
  let seed = 20261225;
  const random = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const pick = <T>(list: readonly T[]) => list[Math.floor(random() * list.length)];
  const colour = () =>
    `#${Math.floor(random() * 0x1000000)
      .toString(16)
      .padStart(6, '0')}`;
  const failures: string[] = [];
  for (let i = 0; i < 3000; i++) {
    const mode = pick(['dark', 'light'] as const);
    const args = [
      colour(),
      colour(),
      mode,
      random() * 7,
      pick(Object.keys(colourParams.shades[mode]) as ShadeName[]),
    ] as const;
    const wrong = broken(deriveCustomPalette(...args).palette);
    if (wrong.length) {
      failures.push(`${args.join(' ')}: ${wrong.join(', ')}`);
    }
  }
  expect(failures).toEqual([]);
});

it('copies a named theme into the same look, but for the frame', () => {
  // A framed theme's focus ring also reads on its frame, so it sits further from the background.
  const focusDiffers = ['deep-sea', 'arcade', 'fire-truck', 'beach-day', 'sherbet', 'pool-party'];
  // These recipes' accents do not reach 3:1 on their islands: the theme draws them darker too.
  const moved: Record<string, string> = { peach: 'darker', 'pool-party': 'darker' };
  for (const theme of namedThemes.filter((t) => !t.highContrast)) {
    const got = deriveCustomPalette(theme.base, theme.accent, theme.mode, theme.tint, theme.shade);
    const differs = Object.entries(got.palette)
      .filter(([role]) => !['frame', 'frameEnd', 'edge'].includes(role))
      .filter(([role, value]) => theme.palette[role as ColourRole] !== value)
      .map(([role]) => role);
    expect(differs, theme.id).toEqual(focusDiffers.includes(theme.id) ? ['focus'] : []);
    expect(got.accentMoved, theme.id).toBe(moved[theme.id] ?? null);
  }
});

it('clamps the tint', () => {
  const look = (tint: number) => deriveCustomPalette('#3b82f6', '#ffb547', 'dark', tint);
  expect(look(0)).toEqual(look(1));
  expect(look(9)).toEqual(look(6));
  expect(look(3.3)).not.toEqual(look(2.5));
});

it('takes a non-finite or missing tint as an end of the range', () => {
  const look = (tint: unknown) =>
    deriveCustomPalette('#3b82f6', '#ffb547', 'dark', tint as number);
  for (const low of [Number.NaN, undefined, null, -Infinity]) {
    expect(look(low), String(low)).toEqual(look(1));
  }
  expect(look(Infinity)).toEqual(look(6));
});

it('draws a shade of the other mode as normal', () => {
  const light = (shade: 'deep' | 'normal') =>
    deriveCustomPalette('#3b82f6', '#ffb547', 'light', 2.5, shade);
  expect(light('deep')).toEqual(light('normal'));
});

it('keeps todays narrow accent range only for the palette of one colour', () => {
  expect(deriveCustomPalette('#000080', '#000080', 'light', 2.5).palette).not.toEqual(
    derivePalette('#000080', 'light', 'balanced'),
  );
});

it('ships the finished named themes', () => {
  expect(namedThemes).toHaveLength(33);
  expect(new Set(namedThemes.map((t) => t.id)).size).toBe(33);
  for (const theme of namedThemes) {
    expect(Object.keys(theme.palette)).toEqual(Object.keys(derivePalette('#8E75FF', 'dark', 'minimal')));
  }
});

it('ships the shades and the tint range a server validates a look with', () => {
  expect(customTintRange).toEqual(colourParams.customTint);
  for (const mode of ['dark', 'light'] as const) {
    expect(themeShades[mode]).toEqual(Object.keys(colourParams.shades[mode]));
  }
});
