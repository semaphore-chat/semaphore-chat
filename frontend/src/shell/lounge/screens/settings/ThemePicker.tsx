/**
 * Settings > Appearance on a server with themes: a grid of named themes for dark and one for light, each with Custom
 * first (design 2026-12-25-themes, sections 4, 9 and 10).
 */
import type { JSX } from 'react';
import { namedThemes, themeShades } from '@semaphore-chat/shared';
import { Button, ColourField, RadioGroup, SelectField, Stack, Text, ThemeGrid } from '../../../../kit';
import type { AppearanceSettings, ModeThemes } from '../../../../hooks/useAppearance';
import { ACCENT_SWATCHES } from './accentSwatches';
import { SettingsGroup } from './parts';

type Mode = AppearanceSettings['mode'];

const CUSTOM = 'custom';

const TITLE: Record<Mode, string> = { dark: 'Dark themes', light: 'Light themes' };

/** Soft, Medium and Strong are the three intensities' tints; a copied theme can hold one in between. */
const STRENGTHS = [
  { value: '1', label: 'Soft' },
  { value: '2.5', label: 'Medium' },
  { value: '5', label: 'Strong' },
];

const capitalised = (name: string) => name.charAt(0).toUpperCase() + name.slice(1);

/** What a copy of a theme leaves out, or null when it is the whole look. */
function leftOut(theme: (typeof namedThemes)[number]): string | null {
  const framed = theme.palette.frame !== theme.palette.ground || theme.palette.frameEnd !== theme.palette.ground;
  if (framed && theme.highContrast) return 'Your copy comes without the colored frame, the outlines and the stronger text.';
  if (framed) return 'Your copy comes without the colored frame.';
  if (theme.highContrast) return 'Your copy comes without the outlines and the stronger text.';
  return null;
}

function CustomControls({ mode, themes, appearance }: { mode: Mode; themes: ModeThemes; appearance: AppearanceSettings }): JSX.Element {
  const { look } = themes;
  const set = (patch: Partial<typeof look>) => appearance.setCustomLook(mode, { ...look, ...patch });
  return (
    <Stack gap="md">
      <ColourField
        label="Background"
        value={look.base}
        onChange={(base) => set({ base })}
        onPreview={(base) => appearance.previewCustomLook(mode, base === null ? null : { ...look, base })}
        swatches={ACCENT_SWATCHES}
      />
      <ColourField
        label="Accent"
        value={look.accent}
        onChange={(accent) => set({ accent })}
        onPreview={(accent) => appearance.previewCustomLook(mode, accent === null ? null : { ...look, accent })}
        swatches={ACCENT_SWATCHES}
        helper="Any color works: the app keeps text readable on it."
      />
      {themes.accentNote !== null && <Text tone="secondary">{`Made ${themes.accentNote} so it stands out.`}</Text>}
      <RadioGroup
        label="Strength"
        orientation="horizontal"
        value={String(look.tint)}
        onChange={(value) => set({ tint: Number(value) })}
        options={STRENGTHS}
      />
      <SelectField
        label="Shade"
        value={look.shade}
        onChange={(shade) => set({ shade: shade as typeof look.shade })}
        options={themeShades[mode].map((shade) => ({ value: shade, label: capitalised(shade) }))}
      />
      {themes.custom !== null && (
        <Stack direction="row" gap="sm">
          <Button variant="ghost" onClick={() => appearance.setCustomLook(mode, null)}>
            Reset
          </Button>
        </Stack>
      )}
    </Stack>
  );
}

function ModeGrid({ mode, appearance }: { mode: Mode; appearance: AppearanceSettings }): JSX.Element {
  const themes = appearance.themes[mode];
  // Without "match system" only the mode in use has a pick to show: a tile there also switches the mode.
  const shown = appearance.matchSystem || appearance.effectiveMode === mode;
  const picked = shown ? (themes.id ?? CUSTOM) : null;
  const theme = namedThemes.find((one) => one.id === picked && one.mode === mode);
  const without = theme ? leftOut(theme) : null;
  return (
    <SettingsGroup title={TITLE[mode]}>
      {appearance.matchSystem && <Text tone="secondary">{`Used when your device is ${mode}.`}</Text>}
      <ThemeGrid
        label={TITLE[mode]}
        value={picked}
        onChange={(value) => appearance.pickTheme(mode, value === CUSTOM ? null : value)}
        options={[
          { value: CUSTOM, name: 'Custom', line: 'Your own colors.', palette: themes.customPalette },
          ...namedThemes
            .filter((one) => one.mode === mode)
            .map((one) => ({
              value: one.id,
              name: one.name,
              line: one.line,
              highContrast: one.highContrast,
              palette: one.palette,
            })),
        ]}
      />
      {picked === CUSTOM && <CustomControls mode={mode} themes={themes} appearance={appearance} />}
      {theme && (
        <Stack gap="xs">
          <Stack direction="row" gap="sm">
            <Button
              variant="soft"
              onClick={() =>
                appearance.setCustomLook(mode, {
                  base: theme.base,
                  accent: theme.accent,
                  tint: theme.tint,
                  shade: theme.shade,
                })
              }
            >
              Start from this theme
            </Button>
          </Stack>
          {without !== null && <Text tone="secondary">{without}</Text>}
        </Stack>
      )}
    </SettingsGroup>
  );
}

/** Both grids, `first` on top. */
export function ThemePicker({ first, appearance }: { first: Mode; appearance: AppearanceSettings }): JSX.Element {
  const order: Mode[] = first === 'dark' ? ['dark', 'light'] : ['light', 'dark'];
  return (
    <>
      {order.map((mode) => (
        <ModeGrid key={mode} mode={mode} appearance={appearance} />
      ))}
    </>
  );
}
