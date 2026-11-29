import { useState } from 'react';
import { ACCENT_NAMES, ACCENT_PRIMARY } from '@semaphore-chat/shared';
import { ColourField, type ColourFieldProps } from '../../kit';
import type { IntensityName, ModeName } from '../../theme/derive/derivePalette';
import { KitStage } from '../fixtures/kitStory';

const SWATCHES = ACCENT_NAMES.map((name) => ({ value: ACCENT_PRIMARY[name], label: name.charAt(0).toUpperCase() + name.slice(1) }));

type DemoProps = { initial?: string } & Partial<Omit<ColourFieldProps, 'value' | 'onChange'>>;

function Demo({ initial = ACCENT_PRIMARY.blue, ...rest }: DemoProps) {
  const [value, setValue] = useState(initial);
  return (
    <ColourField label="Colour" swatches={SWATCHES} value={value} onChange={setValue} helper="Any colour works." {...rest} />
  );
}

/** The named accents as swatches, Blue chosen. */
export const Default = () => (
  <KitStage mode="dark">
    <Demo />
  </KitStage>
);

/** A colour that is no swatch: none chosen, the hex field holds it. */
export const Custom = () => (
  <KitStage mode="dark">
    <Demo initial="#8e75ff" />
  </KitStage>
);

/** Disabled. */
export const Disabled = () => (
  <KitStage mode="dark">
    <Demo disabled />
  </KitStage>
);

/** In a narrow column: the swatches wrap. */
export const Narrow = () => (
  <KitStage mode="dark">
    <div style={{ maxWidth: 200 }}>
      <Demo />
    </div>
  </KitStage>
);

const Themed = ({ mode, base, intensity }: { mode: ModeName; base?: string; intensity?: IntensityName }) => (
  <KitStage mode={mode} base={base} intensity={intensity}>
    <Demo initial={ACCENT_PRIMARY.amber} />
  </KitStage>
);

/** Light, Amber chosen (its check is black). */
export const Light = () => <Themed mode="light" />;

/** Tinted. */
export const Tinted = () => <Themed mode="dark" base="#0d9488" intensity="vibrant" />;
