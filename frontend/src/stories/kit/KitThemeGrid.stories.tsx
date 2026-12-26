import { useState } from 'react';
import { namedThemes } from '@semaphore-chat/shared';
import { ThemeGrid } from '../../kit';
import type { ModeName } from '../../theme/derive/derivePalette';
import { KitStage } from '../fixtures/kitStory';

function Demo({ mode, initial }: { mode: ModeName; initial: string | null }) {
  const [value, setValue] = useState(initial);
  return (
    <ThemeGrid
      label={mode === 'dark' ? 'Dark themes' : 'Light themes'}
      value={value}
      onChange={setValue}
      options={namedThemes
        .filter((theme) => theme.mode === mode)
        .map((theme) => ({
          value: theme.id,
          name: theme.name,
          line: theme.line,
          highContrast: theme.highContrast,
          palette: theme.palette,
        }))}
    />
  );
}

/** Every dark theme, one picked. */
export const Dark = () => (
  <KitStage mode="dark">
    <Demo mode="dark" initial="ember" />
  </KitStage>
);

/** Every light theme on a light page. */
export const Light = () => (
  <KitStage mode="light">
    <Demo mode="light" initial="fire-truck" />
  </KitStage>
);

/** None picked (the other mode's grid without "match system"). */
export const NonePicked = () => (
  <KitStage mode="dark">
    <Demo mode="dark" initial={null} />
  </KitStage>
);
