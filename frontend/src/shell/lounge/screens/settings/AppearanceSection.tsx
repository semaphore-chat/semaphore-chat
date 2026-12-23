/**
 * Settings > Appearance in the new shell (the Appearance mock-up): mode, "match system", a colour and the intensity.
 * Changes apply as you go, with no unsaved-changes bar (the mock-up, and Discord). Every write goes through the app's
 * ThemeProvider (`useAppearanceSettings`), so `useThemeSync` saves it and the old shell, which shows the named accent
 * nearest the colour, keeps working for the same account.
 */
import type { JSX } from 'react';
import { ACCENT_NAMES, ACCENT_PRIMARY } from '@semaphore-chat/shared';
import { ColourField, RadioGroup, Stack, Switch } from '../../../../kit';
import { useElectronAPI } from '../../../../contexts/ElectronContext';
import { useAppearanceSettings, type AppearanceSettings } from '../../../../hooks/useAppearance';
import { SectionHeading, SettingsGroup } from './parts';

const capitalised = (name: string) => name.charAt(0).toUpperCase() + name.slice(1);

/** The old shell's named accents, as ready-made colours. */
export const ACCENT_SWATCHES = ACCENT_NAMES.map((name) => ({ value: ACCENT_PRIMARY[name], label: capitalised(name) }));

const MODE_OPTIONS = [
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
];

const INTENSITY_OPTIONS = [
  { value: 'minimal', label: 'Minimal', description: 'Backgrounds stay close to grey.' },
  { value: 'balanced', label: 'Balanced', description: 'A soft tint of your colour in the backgrounds.' },
  { value: 'vibrant', label: 'Vibrant', description: 'A clear tint of your colour everywhere.' },
];

export function AppearanceSection(): JSX.Element {
  const appearance = useAppearanceSettings();
  // The desktop app does not show real screens in the new shell yet, so it has no choice to offer.
  const showDesign = useElectronAPI() === null;
  return (
    <Stack gap="lg">
      <SectionHeading title="Appearance" description="Pick a colour and the app works out the rest. Changes apply as you go." />
      <SettingsGroup title="Mode">
        <RadioGroup
          label="Mode"
          labelHidden
          orientation="horizontal"
          value={appearance.matchSystem ? appearance.effectiveMode : appearance.mode}
          onChange={(value) => appearance.setMode(value as AppearanceSettings['mode'])}
          options={MODE_OPTIONS}
          disabled={appearance.matchSystem}
        />
        <Switch
          checked={appearance.matchSystem}
          onChange={appearance.setMatchSystem}
          label="Match system"
          description="Follow your device's light or dark setting."
        />
      </SettingsGroup>
      <SettingsGroup title="Colour">
        <ColourField
          label="Colour"
          labelHidden
          value={appearance.baseColor}
          onChange={(hex) => void appearance.setBaseColor(hex)}
          swatches={ACCENT_SWATCHES}
          helper="Any colour works: the app keeps text readable on it."
        />
      </SettingsGroup>
      <SettingsGroup title="Intensity">
        <RadioGroup
          label="Intensity"
          labelHidden
          value={appearance.intensity}
          onChange={(value) => appearance.setIntensity(value as AppearanceSettings['intensity'])}
          options={INTENSITY_OPTIONS}
        />
      </SettingsGroup>
      {showDesign && (
        <SettingsGroup title="Design">
          <Switch
            checked={appearance.newDesign}
            onChange={appearance.setNewDesign}
            label="New design"
            description="The old design will be removed in the next release. Synced to your account."
          />
        </SettingsGroup>
      )}
    </Stack>
  );
}
