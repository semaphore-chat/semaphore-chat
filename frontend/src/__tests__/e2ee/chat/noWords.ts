/** The typed word of the send tests, and the check that nothing sent holds it. */
import { expect } from 'vitest';

export const WORD = 'pineapple';

/** `sent`: whatever left, request bodies and socket payloads. */
export function expectNoWords(...sent: unknown[]): void {
  expect(JSON.stringify(sent)).not.toContain(WORD);
}
