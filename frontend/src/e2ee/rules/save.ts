/**
 * 3.2: the state comes back from a change only by saving it.
 */
import { bump, type State } from './types';

/**
 * Resolves once the text is stored for good, for example when the IndexedDB
 * transaction has completed.
 */
export type Put = (
  text: string,
  number: number,
  stored: number,
) => Promise<void>;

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
  #saving = false;
  #used = false;

  constructor(state: State, value: T) {
    this.#state = state;
    this.#value = value;
  }

  /**
   * `put` gets the text, its number, and the number the stored one must have
   * now (0 for no state yet). It must reject when the stored number is another:
   * something else wrote, and the app loads again and applies the event again.
   * A rejection or a throw gives this object back with the old number, to be
   * saved again. One save runs at a time.
   */
  async save(put: Put): Promise<SaveResult<T>> {
    if (this.#used) throw new TypeError('unsaved state already saved');
    if (this.#saving) throw new TypeError('unsaved state is being saved');
    const stored = this.#state.saves;
    const saves = bump(stored);
    // The held state keeps the old number until the put has succeeded.
    const text = JSON.stringify({ ...this.#state, saves });
    this.#saving = true;
    try {
      await put(text, saves, stored);
    } catch (error) {
      return { ok: false, unsaved: this, error };
    } finally {
      this.#saving = false;
    }
    this.#used = true;
    this.#state.saves = saves;
    return { ok: true, state: this.#state, value: this.#value };
  }
}

export function makeUnsaved<T>(state: State, value: T): Unsaved<T> {
  return new Unsaved(state, value);
}

export type { Unsaved };
