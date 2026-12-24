import { stripBidiOverrides } from './bidi';

/** A message's plain words (its PLAINTEXT spans) as one string, without bidi overrides: a desktop notification body. */
export const plainSpanText = (spans: readonly { type: string; text?: string | null }[]): string =>
  spans
    .filter((span) => span.type === 'PLAINTEXT')
    .map((span) => stripBidiOverrides(span.text ?? ''))
    .join('');
