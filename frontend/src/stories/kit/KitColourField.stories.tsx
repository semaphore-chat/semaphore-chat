import { useState } from 'react';
import { ACCENT_NAMES, ACCENT_PRIMARY } from '@semaphore-chat/shared';
import { ColourDot, ColourField, NameColourPreview, PEOPLE_COLOURS, Text, type ColourFieldProps } from '../../kit';
import type { IntensityName, ModeName } from '../../theme/derive/derivePalette';
import { KitStage } from '../fixtures/kitStory';

const SWATCHES = ACCENT_NAMES.map((name) => ({ value: ACCENT_PRIMARY[name], label: name.charAt(0).toUpperCase() + name.slice(1) }));

type DemoProps = { initial?: string } & Partial<Pick<ColourFieldProps, 'disabled'>>;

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

function NoneDemo({ initial }: { initial: string | null }) {
  const [value, setValue] = useState(initial);
  return <ColourField label="Name colour" noneLabel="No colour" swatches={SWATCHES} value={value} onChange={setValue} />;
}

/** With "No colour" as one more choice, chosen. */
export const None = () => (
  <KitStage mode="dark">
    <NoneDemo initial={null} />
  </KitStage>
);

function PickerDemo({ disabled = false }: { disabled?: boolean }) {
  const [value, setValue] = useState<string>(ACCENT_PRIMARY.blue);
  const [preview, setPreview] = useState<string | null>(null);
  return (
    <>
      <ColourField
        label="Accent"
        swatches={SWATCHES}
        value={preview ?? value}
        onChange={setValue}
        onPreview={setPreview}
        disabled={disabled}
      />
      <Text tone="secondary">{`Chosen: ${value}`}</Text>
    </>
  );
}

/** With the color picker at the end of the hex field: dragging draws, the choice is made when it rests. */
export const Picker = () => (
  <KitStage mode="dark">
    <PickerDemo />
  </KitStage>
);

/** The picker on the light theme, in a narrow column, and disabled. */
export const PickerNarrowLight = () => (
  <KitStage mode="light">
    <div style={{ maxWidth: 200 }}>
      <PickerDemo />
    </div>
    <PickerDemo disabled />
  </KitStage>
);

/** A role's name on both themes: a pale colour, a near-black one, none, and a long name. */
export const Preview = () => (
  <KitStage mode="dark">
    <NameColourPreview name="Event host" colour="#ffff66" />
    <NameColourPreview name="Night shift" colour="#000010" />
    <NameColourPreview name="Member" colour={null} />
    <NameColourPreview
      name="The people who keep the Friday tournament running and water the plants"
      colour="#9aa0ff"
    />
  </KitStage>
);

/** The dot that stands for a role's colour, on dark and light: the presets, black and white. */
export const Dots = () => (
  <>
    {(['dark', 'light'] as const).map((mode) => (
      <KitStage key={mode} mode={mode}>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
          {[...PEOPLE_COLOURS, '#000000', '#ffffff'].map((colour) => (
            <ColourDot key={colour} colour={colour} />
          ))}
        </div>
      </KitStage>
    ))}
  </>
);
