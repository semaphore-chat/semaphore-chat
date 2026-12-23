import { createContext } from 'react';

/** A mentioned or highlighted row: a role colour doesn't reach 4.5:1 on its tint, so names take the text ink. */
export const RowTintedContext = createContext(false);
