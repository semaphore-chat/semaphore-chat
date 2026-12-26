/**
 * A stage that draws the looks a story names, through the app's own path (ThemeProvider → `useAppearance` →
 * KitProvider). The settings are fixed: nothing is read from or written to the browser.
 */
import type { JSX, ReactNode } from 'react';
import { ThemeProvider } from '../../contexts/ThemeContext';
import { useAppearance } from '../../hooks/useAppearance';
import { useThemeSync } from '../../hooks/useThemeSync';
import { KitProvider } from '../../kit';
import { settingsOf, type Looks } from './looks';

function Stage({ sync, children }: { sync: boolean; children: ReactNode }): JSX.Element {
  const { baseColor, mode, intensity, palettes } = useAppearance();
  return (
    <KitProvider base={baseColor} mode={mode} intensity={intensity} palettes={palettes}>
      {sync && <Sync />}
      {children}
    </KitProvider>
  );
}

/** Saves changes, as the app shell does: for the story of a save that fails. */
function Sync(): null {
  useThemeSync();
  return null;
}

export function ThemedStage({ looks, sync = false, children }: { looks: Looks; sync?: boolean; children: ReactNode }): JSX.Element {
  return (
    <ThemeProvider initialSettings={settingsOf(looks)}>
      <Stage sync={sync}>{children}</Stage>
    </ThemeProvider>
  );
}
