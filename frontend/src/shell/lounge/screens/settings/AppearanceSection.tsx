/**
 * Settings > Appearance: mode, "match system", then the named themes (ThemePicker). A server without themes keeps the
 * one color and intensity. Changes apply as you go, with no unsaved-changes bar (the mock-up, and Discord). Every write
 * goes through the app's ThemeProvider (`useAppearanceSettings`), so `useThemeSync` saves it.
 */
import { useState, type JSX } from 'react';
import { useMutationState, useQuery } from '@tanstack/react-query';
import { appearanceSettingsControllerGetSettingsOptions } from '../../../../api-client/@tanstack/react-query.gen';
import { Alert, ColourField, RadioGroup, Skeleton, Stack, Switch } from '../../../../kit';
import { useAppearanceSettings, type AppearanceSettings } from '../../../../hooks/useAppearance';
import { APPEARANCE_SAVE_KEY } from '../../../../data/appearanceSave';
import { ACCENT_SWATCHES } from './accentSwatches';
import { SectionHeading, SettingsGroup } from './parts';
import { ThemePicker } from './ThemePicker';

const MODE_OPTIONS = [
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
];

const INTENSITY_OPTIONS = [
  { value: 'minimal', label: 'Minimal', description: 'Backgrounds stay close to gray.' },
  { value: 'balanced', label: 'Balanced', description: 'A soft tint of your color in the backgrounds.' },
  { value: 'vibrant', label: 'Vibrant', description: 'A clear tint of your color everywhere.' },
];

/** The one color and intensity, for a server without themes. */
function ColorAndIntensity({ appearance }: { appearance: AppearanceSettings }): JSX.Element {
  return (
    <>
      <SettingsGroup title="Color">
        <ColourField
          label="Color"
          labelHidden
          value={appearance.baseColor}
          onChange={(hex) => void appearance.setBaseColor(hex)}
          onPreview={appearance.previewBaseColor}
          swatches={ACCENT_SWATCHES}
          helper="Any color works: the app keeps text readable on it."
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
    </>
  );
}

export function AppearanceSection(): JSX.Element {
  const appearance = useAppearanceSettings();
  const query = useQuery(appearanceSettingsControllerGetSettingsOptions());
  const saves = useMutationState({
    filters: { mutationKey: APPEARANCE_SAVE_KEY },
    select: (mutation) => mutation.state.status,
  });
  // Which grid is on top: the mode in use when the section opened or was last chosen here. A tile that switches the
  // mode leaves the order alone, so the grid does not move from under the pointer.
  const [chosen, setChosen] = useState(appearance.effectiveMode);
  const themed = query.data?.customBaseColor !== undefined;
  const first = appearance.matchSystem ? appearance.effectiveMode : chosen;

  let looks: JSX.Element;
  if (query.data === undefined) {
    looks = query.isError ? (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load your themes.
      </Alert>
    ) : (
      <div role="status" aria-label="Loading themes">
        <Skeleton shape="text" lines={4} />
      </div>
    );
  } else {
    looks = themed ? <ThemePicker first={first} appearance={appearance} /> : <ColorAndIntensity appearance={appearance} />;
  }

  return (
    <Stack gap="lg">
      <SectionHeading
        title="Appearance"
        description={
          query.data !== undefined && !themed
            ? 'Pick a color and the app works out the rest. Changes apply as you go.'
            : 'Pick a theme for dark and one for light. Changes apply as you go.'
        }
      />
      {saves[saves.length - 1] === 'error' && (
        <Alert severity="danger" action={{ label: 'Try again', onClick: appearance.resync }}>
          Your change wasn&apos;t saved.
        </Alert>
      )}
      <SettingsGroup title="Mode">
        <RadioGroup
          label="Mode"
          labelHidden
          orientation="horizontal"
          value={appearance.matchSystem ? appearance.effectiveMode : appearance.mode}
          onChange={(value) => {
            setChosen(value as AppearanceSettings['mode']);
            appearance.setMode(value as AppearanceSettings['mode']);
          }}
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
      {looks}
    </Stack>
  );
}
