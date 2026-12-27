/**
 * 3.2: the state comes back from a change only by saving it.
 */
import { bump, type State } from './types';

export type Put = (text: string, number: number, stored: number) => void;

export type SaveResult<T> =
  | { readonly ok: true; readonly state: State; readonly value: T }
  | {
      readonly ok: false;
      readonly unsaved: Unsaved<T>;
      readonly error: unknown;
    };

/**
 * A changed state that is not saved yet, with what the change answered.
 * `save` consumes it; a failed put gives it back to try again.
 */
class Unsaved<T> {
  readonly #state: State;
  readonly #value: T;
  #used = false;

  constructor(state: State, value: T) {
    this.#state = state;
    this.#value = value;
  }

  /**
   * `put` gets the text, its number, and the number the stored one must have
   * now (0 for no state yet). It must throw when the stored number is another:
   * something else wrote, and the app loads again and applies the event again.
   * A throw gives this object back with the old number, to be saved again.
   */
  save(put: Put): SaveResult<T> {
    if (this.#used) throw new TypeError('unsaved state already saved');
    const stored = this.#state.saves;
    this.#state.saves = bump(stored);
    const text = JSON.stringify(this.#state);
    if (text === undefined) {
      this.#state.saves = stored;
      throw new TypeError('state is not JSON');
    }
    try {
      put(text, this.#state.saves, stored);
    } catch (error) {
      this.#state.saves = stored;
      return { ok: false, unsaved: this, error };
    }
    this.#used = true;
    return { ok: true, state: this.#state, value: this.#value };
  }
}

export function makeUnsaved<T>(state: State, value: T): Unsaved<T> {
  return new Unsaved(state, value);
}

export type { Unsaved };
