/**
 * The state as the app holds it: a frozen object with nothing to read. What it
 * stands for is kept here, and a change takes it away from the handle.
 */
import type { StateData } from './types';

declare const stateBrand: unique symbol;

/** An opaque handle to a state. Every change uses it up. */
export interface State {
  readonly [stateBrand]: true;
}

const held = new WeakMap<object, StateData>();

export function makeHandle(data: StateData): State {
  const handle = Object.freeze(Object.create(null)) as State;
  held.set(handle, data);
  return handle;
}

/** For what only reads. Throws for a used handle and for anything else. */
export function readState(state: State): StateData {
  const data = held.get(state);
  if (data === undefined) throw new TypeError('state is used up or not a state');
  return data;
}

/** For a change: the handle is used up at once. */
export function takeState(state: State): StateData {
  const data = readState(state);
  held.delete(state);
  return data;
}
