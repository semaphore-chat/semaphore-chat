import type { JSX } from 'react';
import { Button, Card, KitProvider, Stack, Text } from '../../kit';
import { useAppearance } from '../../hooks/useAppearance';

interface NewDesignBannerCardProps {
  onTry: () => void;
  onNoThanks: () => void;
}

/**
 * The look of the "Try the new design?" offer, from the kit. Loaded on demand (the kit brings its own fonts, which
 * the old shell's first page load must not carry), so it is the only part of the banner that imports the kit.
 * `KitProvider` gives it the kit theme from the same appearance the rest of the app shows.
 */
export default function NewDesignBannerCard({ onTry, onNoThanks }: NewDesignBannerCardProps): JSX.Element {
  const { baseColor, mode, intensity } = useAppearance();
  return (
    <KitProvider base={baseColor} mode={mode} intensity={intensity}>
      <Card>
        <Stack gap="xs">
          <Text variant="bodyStrong">Try the new design?</Text>
          <Text variant="meta" tone="secondary">
            A cleaner, denser look. You can switch back any time in Settings &gt; Appearance.
          </Text>
        </Stack>
        <Stack gap="sm" direction="row" wrap>
          <div style={{ marginInlineStart: 'auto', display: 'flex', gap: 8 }}>
            <Button variant="ghost" size="sm" onClick={onNoThanks}>
              No thanks
            </Button>
            <Button variant="primary" size="sm" onClick={onTry}>
              Try it
            </Button>
          </div>
        </Stack>
      </Card>
    </KitProvider>
  );
}
