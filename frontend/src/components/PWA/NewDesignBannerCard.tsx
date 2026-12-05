import type { JSX } from 'react';
import { Button, IconButton, KitProvider, Text, mix, useKitPalette } from '../../kit';
import { useAppearance } from '../../hooks/useAppearance';

interface NewDesignBannerCardProps {
  onTry: () => void;
  onNoThanks: () => void;
}

const FULL_TEXT = 'Try the new design: a cleaner, denser look. You can switch back any time in Settings > Appearance.';

function Strip({ onTry, onNoThanks }: NewDesignBannerCardProps): JSX.Element {
  const palette = useKitPalette();
  return (
    <div
      style={{
        boxSizing: 'border-box',
        height: '100%',
        display: 'flex',
        alignItems: 'center',
        gap: 8,
        padding: '0 4px 0 12px',
        // Tinted with the accent, so it reads as a notice without shouting.
        background: mix(palette.accent, palette.surface, 0.22),
        borderBottom: `1px solid ${mix(palette.accent, palette.surface, 0.45)}`,
        color: palette.text,
      }}
    >
      {/* One line, cut with an ellipsis when narrow; the whole text stays in the title and for screen readers. */}
      <span title={FULL_TEXT} style={{ flex: '1 1 0', minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
        <Text variant="bodyStrong">Try the new design:</Text>{' '}
        <Text variant="body">a cleaner, denser look. You can switch back any time in Settings &gt; Appearance.</Text>
      </span>
      <Button variant="primary" size="sm" onClick={onTry}>
        Try it
      </Button>
      <IconButton icon="X" label="No thanks" size="sm" variant="ghost" onClick={onNoThanks} />
    </div>
  );
}

/**
 * The look of the "Try the new design" notice strip, from the kit. Loaded on demand (the kit brings its own fonts,
 * which the old shell's first page load must not carry), so it is the only part of the banner that imports the kit.
 * `KitProvider` gives it the kit theme from the same appearance the rest of the app shows.
 */
export default function NewDesignBannerCard(props: NewDesignBannerCardProps): JSX.Element {
  const { baseColor, mode, intensity } = useAppearance();
  return (
    <KitProvider base={baseColor} mode={mode} intensity={intensity}>
      <Strip {...props} />
    </KitProvider>
  );
}
