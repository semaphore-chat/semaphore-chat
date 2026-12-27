/**
 * For tests only: the data behind a handle, and facts made from plain values.
 * The index does not export this, and lint refuses the import outside tests.
 */
export { readState as stateDataForTest } from './handle';
export { madeFact as factForTest } from './facts';
export type { StateData } from './types';
