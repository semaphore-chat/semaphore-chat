import { useEffect, useId, useState, type JSX } from 'react';
import { styled, useTheme } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { kitTheme } from '../theme/KitProvider';
import { focusRing } from '../theme/states';
import { FieldLabelText } from './fieldLabel';
import { TextField } from './TextField';
import { ColourPicker } from './ColourPicker';
import { Icon } from '../display/Icon';
import { readableBackground } from '../theme/readable';
import { transientProps } from '../theme/transientProps';
import { visuallyHidden } from '../theme/a11y';
import { parseHex } from './parseHex';

export interface ColourSwatch {
  /** `#rrggbb`. */
  value: string;
  /** Names the swatch for screen readers and its tooltip ("Ocean Teal"). */
  label: string;
}

export type ColourFieldProps = ColourFieldBase &
  (
    | {
        noneLabel?: undefined;
        /** The colour, `#rrggbb` (any case). */
        value: string;
        /** Called with a lower-case `#rrggbb`: a swatch, or a valid hex typed in the field. */
        onChange: (value: string) => void;
      }
    | {
        /** Offers "no colour" as one more choice after the swatches, named this ("No colour"). */
        noneLabel: string;
        value: string | null;
        /** As above, and `null` for the "no colour" choice. */
        onChange: (value: string | null) => void;
      }
  );

interface ColourFieldBase {
  /** Names the field; shown above it. */
  label: string;
  /** Called when the hex field starts or stops holding something that is not a colour, so a form can hold its save. */
  onInvalidChange?: (invalid: boolean) => void;
  /** The ready-made colours, shown as a row of swatches before the hex field. */
  swatches: readonly ColourSwatch[];
  helper?: string;
  disabled?: boolean;
  /**
   * Adds a color picker at the end of the hex field. Called with each color passed over while it is dragged and with
   * null when that ends: draw it without saving. `onChange` gets the settled color once.
   */
  onPreview?: (value: string | null) => void;
  /** Hides the label visually (a heading above already says it); it still names the group. */
  labelHidden?: boolean;
}

const SIZE = tokens.control.md;

const Root = styled('div')({
  display: 'flex',
  flexDirection: 'column',
  gap: `${tokens.space.sm}px`,
  minWidth: 0,
  maxWidth: '100%',
});

const Swatches = styled('div')({
  display: 'flex',
  flexWrap: 'wrap',
  gap: `${tokens.space.sm}px`,
});

const SwatchLabel = styled('label')({
  position: 'relative',
  display: 'block',
  width: `${SIZE}px`,
  height: `${SIZE}px`,
  cursor: 'pointer',
  '&:has(:disabled)': { cursor: 'default' },
});

const SwatchInput = styled('input')({
  position: 'absolute',
  inset: 0,
  width: '100%',
  height: '100%',
  margin: 0,
  opacity: 0,
  cursor: 'inherit',
  // The mark keeps its size; a finger's target reaches the touch minimum (the swatches' gap holds both outsets).
  '@media (pointer: coarse)': {
    inset: `${-(tokens.layout.touchTarget - SIZE) / 2}px`,
    width: `${tokens.layout.touchTarget}px`,
    height: `${tokens.layout.touchTarget}px`,
  },
});

const SwatchMark = styled('span', { shouldForwardProp: transientProps })<{ $colour: string; $on: boolean; $ink: string }>(
  ({ theme, $colour, $on, $ink }) => {
    const { palette } = kitTheme(theme);
    return {
      boxSizing: 'border-box',
      display: 'flex',
      alignItems: 'center',
      justifyContent: 'center',
      width: '100%',
      height: '100%',
      borderRadius: `${tokens.radius.full}px`,
      background: $colour,
      color: $ink,
      pointerEvents: 'none',
      // The chosen swatch: a ring of the text colour with a gap of the surface, and a check.
      boxShadow: $on
        ? `0 0 0 ${tokens.border.selected}px ${palette.surface}, 0 0 0 ${2 * tokens.border.selected}px ${palette.text}`
        : `inset 0 0 0 ${tokens.border.hairline}px ${palette.hairline}`,
      transition: `transform ${tokens.motion.fast}ms`,
      '@media (hover: hover)': { 'label:hover > input:not(:disabled) ~ &': { transform: 'scale(1.08)' } },
      'input:focus-visible ~ &': focusRing(palette, 2 * tokens.border.selected + tokens.border.focusOffset),
      'input:disabled ~ &': { opacity: tokens.state.disabled },
    };
  },
);

const INKS = ['#000000', '#ffffff'] as const;

/** The ink a check reads in on `colour`: black or white. */
function inkOn(colour: string): string {
  return readableBackground(colour, INKS)?.ink ?? INKS[1];
}

const FULL_HEX = /^#?[0-9a-f]{6}$/i;

/**
 * A colour: a row of ready-made swatches (native radios, so arrows move between them) and a hex field for any other.
 * With `noneLabel` there is one more radio, for no colour (`value` null).
 * Controlled by `value`. The field keeps what is typed and calls `onChange` once it is six digits, or on blur or Enter for a valid shorthand (`#abc`); a value from
 * outside (a swatch, a reset) replaces the text.
 */
export function ColourField({
  label,
  value,
  onChange,
  swatches,
  helper,
  disabled = false,
  labelHidden = false,
  noneLabel,
  onInvalidChange,
  onPreview,
}: ColourFieldProps): JSX.Element {
  const uid = useId();
  const labelId = `${uid}-label`;
  const { palette } = kitTheme(useTheme());
  /** '' is "no colour". */
  const current = value === null ? '' : (parseHex(value) ?? value.toLowerCase());
  const choose = onChange as (next: string | null) => void;
  const [text, setText] = useState(current);
  useEffect(() => {
    setText((typed) => (parseHex(typed) === current ? typed : current));
  }, [current]);
  const typedColour = parseHex(text);
  const invalid = !typedColour && text.trim() !== '';
  useEffect(() => {
    onInvalidChange?.(invalid);
  }, [invalid, onInvalidChange]);
  /** Blur or Enter: a valid colour (the three-digit shorthand too) that differs from the current one is the choice. */
  const commitText = () => {
    if (typedColour) {
      if (typedColour !== current) choose(typedColour);
      return;
    }
    if (text.trim() !== '') return;
    // Emptied: that is "no colour" where there is such a choice, else the colour comes back.
    if (noneLabel === undefined) setText(current);
    else if (current !== '') choose(null);
  };

  return (
    <Root role="group" aria-labelledby={labelId}>
      <FieldLabelText id={labelId} style={labelHidden ? visuallyHidden : undefined}>
        {label}
      </FieldLabelText>
      <Swatches role="radiogroup" aria-label={`${label}: ready-made colors`}>
        {swatches.map((swatch) => {
          const colour = parseHex(swatch.value) ?? swatch.value;
          const on = colour === current;
          return (
            <SwatchLabel key={colour} title={swatch.label}>
              <SwatchInput
                type="radio"
                name={`${uid}-swatch`}
                value={colour}
                checked={on}
                disabled={disabled}
                aria-label={swatch.label}
                onChange={() => choose(colour)}
                // A checked radio sends no change: a click on it still drops whatever the field holds.
                onClick={() => setText(colour)}
              />
              <SwatchMark aria-hidden="true" $colour={colour} $on={on} $ink={inkOn(colour)}>
                {on && <Icon name="Check" size="md" tone="inherit" />}
              </SwatchMark>
            </SwatchLabel>
          );
        })}
        {noneLabel !== undefined && (
          <SwatchLabel title={noneLabel}>
            <SwatchInput
              type="radio"
              name={`${uid}-swatch`}
              value=""
              checked={current === ''}
              disabled={disabled}
              aria-label={noneLabel}
              onChange={() => choose(null)}
              onClick={() => setText('')}
            />
            <SwatchMark aria-hidden="true" $colour={palette.fill} $on={current === ''} $ink={palette.text}>
              {/* Struck whether chosen or not: the ring marks the choice, the mark says what it is. */}
              <Icon name="Ban" size="md" tone="inherit" />
            </SwatchMark>
          </SwatchLabel>
        )}
      </Swatches>
      <TextField
        label={`${label} (hex)`}
        value={text}
        onChange={(next) => {
          setText(next);
          // Only a full six digits while typing: "#abc" may be on its way to "#abcdef".
          if (!FULL_HEX.test(next.trim())) return;
          const parsed = parseHex(next);
          if (parsed && parsed !== current) choose(parsed);
        }}
        onBlur={commitText}
        onKeyDown={(event) => {
          if (event.key === 'Enter') commitText();
        }}
        placeholder="#8e75ff"
        endAdornment={
          onPreview && (
            <ColourPicker
              label={`${label} picker`}
              value={current || palette.fill}
              onPreview={onPreview}
              onChange={(hex) => {
                setText(hex);
                choose(hex);
              }}
              disabled={disabled}
            />
          )
        }
        helper={helper}
        error={invalid ? 'Enter a color like #8e75ff.' : undefined}
        disabled={disabled}
        maxLength={7}
        autoComplete="off"
      />
    </Root>
  );
}
