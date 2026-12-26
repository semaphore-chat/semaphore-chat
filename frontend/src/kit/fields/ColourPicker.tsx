import { useCallback, useEffect, useRef, useState, type JSX } from 'react';
import { styled } from '@mui/material/styles';
import { tokens } from '../../theme/generated/tokens';
import { Icon } from '../display/Icon';
import { Tooltip } from '../overlays/Tooltip';
import { kitTheme } from '../theme/KitProvider';
import { readableBackground } from '../theme/readable';
import { focusRing } from '../theme/states';
import { transientProps } from '../theme/transientProps';
import { touchOutset } from '../controls/hitArea';
import { parseHex } from './parseHex';

/** How long the color has to rest before a drag counts as a choice. */
export const PICKER_SETTLE_MS = 600;

export interface ColourPickerProps {
  /** The accessible name ("Accent picker"). */
  label: string;
  /** `#rrggbb`: the color the swatch shows. */
  value: string;
  /** Called for every color passed over while picking, and with null once the choice is made: draw it, do not save it. */
  onPreview?: (value: string | null) => void;
  /** Called once with the lower-case `#rrggbb` the picker came to rest on. */
  onChange: (value: string) => void;
  disabled?: boolean;
}

const Box = styled('span')({
  position: 'relative',
  display: 'block',
  flexShrink: 0,
  width: `${tokens.control.sm}px`,
  height: `${tokens.control.sm}px`,
});

const Input = styled('input')({
  position: 'absolute',
  inset: 0,
  width: '100%',
  height: '100%',
  margin: 0,
  padding: 0,
  opacity: 0,
  cursor: 'pointer',
  '&:disabled': { cursor: 'default' },
  // The mark keeps its size; a finger's target reaches the touch minimum.
  '@media (pointer: coarse)': {
    inset: `${-touchOutset('sm')}px`,
    width: `${tokens.layout.touchTarget}px`,
    height: `${tokens.layout.touchTarget}px`,
  },
});

const Mark = styled('span', { shouldForwardProp: transientProps })<{ $colour: string; $ink: string }>(
  ({ theme, $colour, $ink }) => {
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
      boxShadow: `inset 0 0 0 ${tokens.border.hairline}px ${palette.hairline}`,
      pointerEvents: 'none',
      'input:focus-visible ~ &': focusRing(palette, tokens.border.focusOffset),
      'input:disabled ~ &': { opacity: tokens.state.disabled },
    };
  },
);

const INKS = ['#000000', '#ffffff'] as const;

/**
 * The browser's own color picker behind a round swatch of the current color. Dragging in it previews; the choice is
 * made once, when the color has rested for `PICKER_SETTLE_MS` or the picker loses focus.
 */
export function ColourPicker({ label, value, onPreview, onChange, disabled = false }: ColourPickerProps): JSX.Element {
  const current = parseHex(value) ?? '#000000';
  const [dragged, setDragged] = useState<string | null>(null);
  const shown = dragged ?? current;
  const pending = useRef<{ from: string; to: string } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const handlers = useRef({ onPreview, onChange });
  handlers.current = { onPreview, onChange };

  const settle = useCallback(() => {
    clearTimeout(timer.current);
    const drag = pending.current;
    if (drag === null) return;
    pending.current = null;
    setDragged(null);
    if (drag.to !== drag.from) handlers.current.onChange(drag.to);
    handlers.current.onPreview?.(null);
  }, []);
  // Leaving the screen mid-drag keeps the choice.
  useEffect(() => settle, [settle]);

  return (
    <Tooltip label="Pick a color">
      <Box>
        <Input
          type="color"
          aria-label={label}
          value={shown}
          disabled={disabled}
          // React's change is the input event: it fires all through a drag.
          onChange={(event) => {
            const to = event.target.value.toLowerCase();
            pending.current = { from: pending.current?.from ?? current, to };
            setDragged(to);
            handlers.current.onPreview?.(to);
            clearTimeout(timer.current);
            timer.current = setTimeout(settle, PICKER_SETTLE_MS);
          }}
          onBlur={settle}
        />
        <Mark aria-hidden="true" $colour={shown} $ink={readableBackground(shown, INKS)?.ink ?? INKS[1]}>
          <Icon name="SwatchBook" size="sm" tone="inherit" />
        </Mark>
      </Box>
    </Tooltip>
  );
}
