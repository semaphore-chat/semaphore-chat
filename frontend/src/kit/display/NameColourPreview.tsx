import { useContext, type JSX } from 'react';
import { tokens } from '../../theme/generated/tokens';
import { derivePalette, type ModeName } from '../../theme/derive/derivePalette';
import { roleColour } from '../../theme/derive/roleColour';
import { KitAppearanceContext } from '../theme/KitAppearance';

export interface NameColourPreviewProps {
  /** The name to draw. */
  name: string;
  /** The chosen colour, `#rrggbb`, or null for none (the name is drawn in `text`). */
  colour: string | null;
}

const MODES: readonly { mode: ModeName; label: string }[] = [
  { mode: 'dark', label: 'Dark theme' },
  { mode: 'light', label: 'Light theme' },
];

/**
 * A name in its role colour as it will look on the dark and on the light theme, whichever is on now. Both are derived
 * from the colour and intensity of the `KitProvider` it is in.
 */
export function NameColourPreview({ name, colour }: NameColourPreviewProps): JSX.Element {
  const appearance = useContext(KitAppearanceContext);
  if (appearance === null) throw new Error('Kit components must be rendered inside <KitProvider>.');
  const { base, intensity } = appearance;
  return (
    <div role="group" aria-label="Name preview" style={{ display: 'flex', flexWrap: 'wrap', gap: tokens.space.sm, minWidth: 0 }}>
      {MODES.map(({ mode, label }) => {
        const palette = derivePalette(base, mode, intensity);
        return (
          <div
            key={mode}
            data-preview-mode={mode}
            style={{
              flex: '1 1 0',
              minWidth: `${tokens.control.md * 3}px`,
              boxSizing: 'border-box',
              padding: tokens.space.md,
              borderRadius: tokens.radius.card,
              border: `${tokens.border.hairline}px solid ${palette.hairline}`,
              background: palette.surface,
            }}
          >
            <div style={{ color: palette.textSecondary, fontSize: tokens.text.meta.size, lineHeight: `${tokens.text.meta.line}px` }}>
              {label}
            </div>
            <div
              data-preview-name
              style={{
                color: roleColour(colour, palette, mode) ?? palette.text,
                fontSize: tokens.text.name.size,
                lineHeight: `${tokens.text.name.line}px`,
                fontWeight: tokens.text.name.weight,
                overflow: 'hidden',
                textOverflow: 'ellipsis',
                whiteSpace: 'nowrap',
              }}
            >
              <bdi>{name}</bdi>
            </div>
          </div>
        );
      })}
    </div>
  );
}
