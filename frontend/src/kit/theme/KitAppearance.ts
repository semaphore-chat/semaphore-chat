import { createContext } from 'react';
import type { IntensityName } from '../../theme/derive/derivePalette';

/** What the `KitProvider` above derives its palette from, for a kit component that shows the other mode. */
export const KitAppearanceContext = createContext<{ base: string; intensity: IntensityName } | null>(null);
