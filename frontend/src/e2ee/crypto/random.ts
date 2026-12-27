/**
 * Random bytes: every key, nonce and salt is drawn inside the writer from the
 * injected source, whose default is `crypto.getRandomValues`.
 */

export type RandomSource = (out: Uint8Array) => void;

export function systemRandom(out: Uint8Array): void {
  const cryptoValue = globalThis.crypto;
  if (
    typeof cryptoValue !== 'object' ||
    cryptoValue === null ||
    typeof cryptoValue.getRandomValues !== 'function'
  ) {
    throw new Error('WebCrypto is unavailable');
  }
  cryptoValue.getRandomValues(out);
}

/** Fill one new array of `length` bytes from the source. */
export function drawBytes(
  random: RandomSource | undefined,
  length: number,
): Uint8Array {
  const out = new Uint8Array(length);
  (random ?? systemRandom)(out);
  return out;
}
