/**
 * The order of a DM's live events: one that has to wait for its message to be opened holds back those after it,
 * so that none overtakes it. With nothing waiting, an event is carried out at once, in the same tick.
 */
import { logger } from '../../utils/logger';

const tails = new Map<string, Promise<void>>();
let generation = 0;

/** The promise of `run`'s turn, or nothing if it has run already and left nothing to wait for. */
export function inDmOrder(dm: string, run: () => void | Promise<void>): Promise<void> | void {
  const before = tails.get(dm);
  const asked = generation;
  const result = before
    ? before.then(() => (asked === generation ? run() : undefined))
    : run();
  if (!result) return;
  const tail: Promise<void> = result
    .catch((error: unknown) => logger.warn('[e2ee] a message event failed', (error as Error)?.name))
    .then(() => {
      if (tails.get(dm) === tail) tails.delete(dm);
    });
  tails.set(dm, tail);
  return tail;
}

/** At sign-out: what waits is not carried out. */
export function clearDmOrder(): void {
  generation += 1;
  tails.clear();
}
