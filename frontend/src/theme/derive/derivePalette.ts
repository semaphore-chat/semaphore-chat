/**
 * The colour palette derivation: a direct port of `design/gen/colour_ref.py`,
 * the definition of the algorithm.
 *
 * `design/colour.json`, rendered to `colourParams.ts`, holds the parameters.
 * Decisions (gamut, contrast) are taken on the rounded 8-bit colour and on fixed
 * step grids, exactly as the reference does, so the web client, the Rust client
 * and the shared vectors cannot drift on a floating-point rounding difference.
 */

import { colourParams, colourRoles, colourShades } from '../generated/colourParams';
import { contrastRatio, parseHex, toOklch, toRgb } from './oklch';

export type ModeName = 'dark' | 'light';
export type IntensityName = 'minimal' | 'balanced' | 'vibrant';
export type ColourRole = (typeof colourRoles)[number];
export type Palette = Record<ColourRole, string>;
export type ShadeName = (typeof colourShades)[number];
export type AccentMoved = 'lighter' | 'darker';
export interface CustomPalette {
  palette: Palette;
  /** Set when the drawn `accent` differs visibly from the picked one, so a picker can say so. */
  accentMoved: AccentMoved | null;
}

/** The mode roles that are a `[lightness, chroma]` pair. */
type ModeRoleName =
  | 'ground'
  | 'surface'
  | 'fill'
  | 'hairline'
  | 'text'
  | 'textSecondary'
  | 'textDim';

type StatusName = 'positive' | 'warning' | 'danger';
type Rgb = [number, number, number];

/** `[r, g, b]` as `#rrggbb`, plus an optional alpha as `#rrggbbaa`. */
function hex(rgb: readonly number[], alpha?: number): string {
  const base = `#${rgb.map((c) => c.toString(16).padStart(2, '0')).join('')}`;
  if (alpha === undefined) {
    return base;
  }
  return base + Math.floor(alpha * 255 + 0.5).toString(16).padStart(2, '0');
}

/**
 * Move lightness in steps of 0.002 until the 8-bit colour reaches `target` on
 * every background and 4.5 on every one of `rows` and, when inks are given, until
 * one of them reaches 4.5 on it.
 */
export function ensure(
  L: number,
  C: number,
  h: number,
  against: readonly Rgb[],
  target: number,
  direction: number,
  inks?: readonly Rgb[],
  rows: readonly Rgb[] = [],
): Rgb {
  let rgb: Rgb = [0, 0, 0];
  for (let i = 0; i < 501; i++) {
    rgb = toRgb(L + direction * 0.002 * i, C, h);
    if (
      against.every((bg) => contrastRatio(rgb, bg) >= target) &&
      rows.every((bg) => contrastRatio(rgb, bg) >= 4.5) &&
      (inks === undefined || inks.some((ink) => contrastRatio(ink, rgb) >= 4.5))
    ) {
      return rgb;
    }
  }
  return rgb;
}

/** Which way `drawn` moved from `picked` in OKLab lightness, `null` when it does not show. */
function accentMoved(picked: string, drawn: string): AccentMoved | null {
  const delta = toOklch(parseHex(drawn))[0] - toOklch(parseHex(picked))[0];
  if (Math.abs(delta) < colourParams.accentMovedL) {
    return null;
  }
  return delta > 0 ? 'lighter' : 'darker';
}

/** How strongly the kits mix the accent into the surface on a mentioned and a highlighted row. */
const ROW_TINTS = [0.08, 0.16];

/** Every role. `shade` is one of the mode's `colourParams.shades`, `accentRange` the lightness
 * range the picked accent is held to, `onRows` that textSecondary also reads on tinted message
 * rows (themes and custom looks). */
function build(
  mode: ModeName,
  base: string,
  accentPicked: string,
  tint: number,
  shade: ShadeName,
  accentRange: readonly [number, number],
  onRows: boolean,
): Palette {
  const shades: Readonly<Record<string, object>> = colourParams.shades[mode];
  const p = {
    ...colourParams.modes[mode],
    ...(Object.prototype.hasOwnProperty.call(shades, shade) ? shades[shade] : {}),
  };
  const direction = mode === 'dark' ? 1 : -1;
  const [, Cb, h] = toOklch(parseHex(base));
  const [La, Ca, ha] = toOklch(parseHex(accentPicked));
  const scale = Math.min(1, Cb / colourParams.chromaReference);
  const neutral = (name: ModeRoleName, tinted: boolean): Rgb => {
    const [L, C] = p[name];
    return [L, C * scale * (tinted ? tint : 1), h];
  };

  const ground = toRgb(...neutral('ground', true));
  const surface = toRgb(...neutral('surface', true));
  const fill = toRgb(...neutral('fill', true));
  const hairline = toRgb(...neutral('hairline', true));
  const surfaces: Rgb[] = [ground, surface, fill];

  const text = ensure(...neutral('text', false), surfaces, 4.5, direction);
  const textDim = ensure(...neutral('textDim', false), surfaces.slice(0, 2), 4.5, direction);

  const [lo, hi] = accentRange;
  const accentL = Math.min(hi, Math.max(lo, La));
  const ink = toRgb(colourParams.ink[0], colourParams.ink[1] * scale, h);
  const paper = toRgb(colourParams.paper[0], colourParams.paper[1] * scale, h);
  const accent = ensure(accentL, Ca, ha, surfaces.slice(0, 2), 3, direction, [ink, paper]);
  const rows = (onRows ? ROW_TINTS : []).map(
    (alpha) => surface.map((u, i) => Math.floor(u + (accent[i] - u) * alpha + 0.5)) as Rgb,
  );
  const textSecondary = ensure(
    ...neutral('textSecondary', false),
    surfaces,
    4.5,
    direction,
    undefined,
    rows,
  );
  const focus = ensure(accentL, Ca, ha, surfaces, 3, direction);
  const accentText = ensure(
    accentL,
    Ca,
    ha,
    surfaces,
    colourParams.accentTextContrast,
    direction,
  );
  const onAccent = contrastRatio(ink, accent) >= contrastRatio(paper, accent) ? ink : paper;

  const status = (name: StatusName): Rgb => {
    const [Ls, Cs, hs] = toOklch(parseHex(colourParams.status[name]));
    return ensure(Ls, Cs, hs, surfaces, 4.5, direction, [ink, paper]);
  };
  const positive = status('positive');
  const warning = status('warning');
  const danger = status('danger');
  const onDanger = contrastRatio(ink, danger) >= contrastRatio(paper, danger) ? ink : paper;
  const onPositive = contrastRatio(ink, positive) >= contrastRatio(paper, positive) ? ink : paper;

  const [scrimL, scrimC, scrimAlpha] = p.scrim;
  const palette: Palette = {
    ground: hex(ground),
    surface: hex(surface),
    fill: hex(fill),
    hairline: hex(hairline),
    text: hex(text),
    textSecondary: hex(textSecondary),
    textDim: hex(textDim),
    accent: hex(accent),
    onAccent: hex(onAccent),
    accentText: hex(accentText),
    focus: hex(focus),
    positive: hex(positive),
    warning: hex(warning),
    danger: hex(danger),
    onDanger: hex(onDanger),
    onPositive: hex(onPositive),
    scrim: hex(toRgb(scrimL, scrimC * scale, h), scrimAlpha),
    // Named themes paint a frame and island outlines; a derived palette has neither.
    frame: hex(ground),
    frameEnd: hex(ground),
    edge: hex(surface),
  };
  return palette;
}

function checkMode(mode: ModeName): void {
  if (!Object.prototype.hasOwnProperty.call(colourParams.modes, mode)) {
    throw new RangeError(`unknown color mode: ${String(mode)}`);
  }
}

/**
 * Today's palette of one colour, for a person with no accent of their own: accent = base, the
 * mode's own lightnesses and its narrow accent range.
 */
export function derivePalette(
  base: string,
  mode: ModeName,
  intensity: IntensityName,
): Palette {
  checkMode(mode);
  if (!Object.prototype.hasOwnProperty.call(colourParams.intensity, intensity)) {
    throw new RangeError(`unknown color intensity: ${String(intensity)}`);
  }
  const { accentL } = colourParams.modes[mode];
  return build(mode, base, base, colourParams.intensity[intensity], 'normal', accentL, false);
}

/**
 * A person's custom look for one mode, the roles as `#rrggbb` (scrim `#rrggbbaa`): the themes'
 * accent range, any `tint` (clamped to `colourParams.customTint`) and any shade of the mode
 * (another draws as `normal`).
 */
export function deriveCustomPalette(
  base: string,
  accentPicked: string,
  mode: ModeName,
  tint: number,
  shade: ShadeName = 'normal',
): CustomPalette {
  checkMode(mode);
  const [lo, hi] = colourParams.customTint;
  const palette = build(
    mode,
    base,
    accentPicked,
    // Written so that a NaN or missing tint is the low end.
    tint > lo ? Math.min(hi, tint) : lo,
    shade,
    colourParams.themeAccentL[mode],
    true,
  );
  return { palette, accentMoved: accentMoved(accentPicked, palette.accent) };
}
