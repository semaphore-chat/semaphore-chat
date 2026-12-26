import { createContext } from 'react';
import type { ModeName, Palette } from '../../theme/derive/derivePalette';

/** The palette the `KitProvider` above draws each mode in, for a kit component that shows the other one. */
export const KitAppearanceContext = createContext<((mode: ModeName) => Palette) | null>(null);
