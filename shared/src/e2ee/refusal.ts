/**
 * The three outcomes of reading a format: good, too new (an unknown version,
 * suite, kind or `v`) and damaged; plus waiting for a missing list. A refused
 * read names the reader step that refused it.
 */

export type Outcome = 'tooNew' | 'damaged' | 'waiting';

export interface Refusal {
  readonly outcome: Outcome;
  readonly step: number;
  readonly reason: string;
}

export type ReadResult<T> = T | Refusal;

export function refused(
  outcome: Outcome,
  step: number,
  reason: string,
): Refusal {
  return { outcome, step, reason };
}

export function isRefusal<T>(value: T | Refusal): value is Refusal {
  return (
    typeof value === 'object' &&
    value !== null &&
    'outcome' in value &&
    'step' in value &&
    'reason' in value &&
    typeof value.outcome === 'string' &&
    typeof value.step === 'number' &&
    typeof value.reason === 'string'
  );
}

/** The outcome as the vector files write it. */
export function outcomeText(outcome: Outcome): string {
  return outcome === 'tooNew' ? 'too new' : outcome;
}
