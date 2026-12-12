/**
 * The most characters of text a message may contain, shared by the server and
 * every client. Counted in Unicode code points over the text the message's
 * spans produce (see {@link messageTextLength}), not UTF-16 units or bytes.
 */
export const MAX_MESSAGE_LENGTH = 4000;

/**
 * The most spans one message may carry. A message of {@link MAX_MESSAGE_LENGTH}
 * characters cannot reasonably need more; the cap bounds the span rows a send
 * creates and the work a reader does drawing them.
 */
export const MAX_MESSAGE_SPANS = 1000;

/**
 * The `specialKind` values a special mention (`@here`, `@channel`) may name.
 * Anything else is refused rather than rendered: clients draw the kind as the
 * mention text.
 */
export const SPECIAL_MENTION_KINDS = ['here', 'channel'] as const;

/**
 * What a channel mention is counted as. Its name belongs to the reader, so the
 * server has no display text of its own to count; readers fall back to
 * `#unknown-channel` (16 characters) for a channel they cannot see, so that is
 * the length used here.
 */
export const CHANNEL_MENTION_TEXT = '#unknown-channel';

/**
 * The span columns that contribute to a message's length. Structural on
 * purpose: the server's Prisma spans, the generated client types and the
 * clients' own span types all satisfy it.
 */
export interface MessageLengthSpan {
  type: string;
  text?: string | null;
  userId?: string | null;
  specialKind?: string | null;
  communityId?: string | null;
  aliasId?: string | null;
  channelId?: string | null;
}

/**
 * The visible text one span contributes, as the clients render it. A mention
 * counts by its display text (`@name`), which the sender stored on the span;
 * the id fallbacks cover a hand-crafted span that left it out.
 */
export function messageSpanText(span: MessageLengthSpan): string {
  switch (span.type) {
    case 'USER_MENTION':
      return span.text || (span.userId ? `@${span.userId}` : '');
    case 'SPECIAL_MENTION': {
      // Renderers draw `@${specialKind}` from the id rather than the stored
      // text (`@here`). The native app draws a non-empty `text` in its place,
      // so count whichever is longer: neither rendering can then exceed the
      // limit.
      const drawnFromKind = `@${span.specialKind ?? ''}`;
      const text = span.text ?? '';
      return text.length > drawnFromKind.length ? text : drawnFromKind;
    }
    case 'COMMUNITY_MENTION':
      return span.text || (span.communityId ? `@${span.communityId}` : '');
    case 'ALIAS_MENTION':
      return span.text || (span.aliasId ? `@${span.aliasId}` : '');
    // A #channel mention stores only the id, and its name is the reader's, so
    // the server has no display text to count. Count the 16 characters of the
    // `#unknown-channel` fallback readers show.
    case 'CHANNEL_MENTION':
      return CHANNEL_MENTION_TEXT;
    default:
      return span.text ?? '';
  }
}

/** The plain text a message's spans produce, in reading order. */
export function messageText(spans: readonly MessageLengthSpan[]): string {
  return spans.map(messageSpanText).join('');
}

/**
 * A message's length in Unicode code points: an emoji outside the BMP counts
 * as one, and combining sequences count by their code points. This is the
 * number {@link MAX_MESSAGE_LENGTH} limits.
 */
export function messageTextLength(
  spans: readonly MessageLengthSpan[],
): number {
  return Array.from(messageText(spans)).length;
}
