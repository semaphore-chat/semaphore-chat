import { derivePalette, type Palette } from '../../../frontend/src/theme/derive/derivePalette';
import { namedThemes, type NamedTheme } from './shared';

export type Mode = 'dark' | 'light';
export const PREFIX = { dark: 'td', light: 'tl' } as const;
/** "Custom", untouched: Sky Blue on Balanced. */
export const ownPalette = (mode: Mode): Palette => derivePalette('#3b82f6', mode, 'balanced');
export const themesOf = (mode: Mode): NamedTheme[] => namedThemes.filter((t) => t.mode === mode);
export const cssVars = (p: object, prefix = '--') =>
  Object.entries(p).map(([k, v]) => `${prefix}${k}:${v};`).join('');

export function themeCss(): string {
  const rule = (selector: string, p: object, mode: Mode) => `${selector}{${cssVars(p)}color-scheme:${mode}}\n`;
  return [
    rule('.site', ownPalette('dark'), 'dark'),
    ...themesOf('dark').map((t) => rule(`.site:has(#td-${t.id}:checked)`, t.palette, 'dark')),
    rule('.site:has(#lt:checked)', ownPalette('light'), 'light'),
    ...themesOf('light').map((t) => rule(`.site:has(#lt:checked):has(#tl-${t.id}:checked)`, t.palette, 'light')),
  ].join('');
}
