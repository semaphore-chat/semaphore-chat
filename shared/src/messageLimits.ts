/**
 * The most characters of text a message may contain, shared by the server and
 * every client. Counted in Unicode code points over the text the message's
 * spans produce (see {@link messageTextLength}), not UTF-16 units or bytes.
 */
export const MAX_MESSAGE_LENGTH = 4000;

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
    case 'SPECIAL_MENTION':
      return span.text || (span.specialKind ? `@${span.specialKind}` : '');
    case 'COMMUNITY_MENTION':
      return span.text || (span.communityId ? `@${span.communityId}` : '');
    case 'ALIAS_MENTION':
      return span.text || (span.aliasId ? `@${span.aliasId}` : '');
    // A #channel mention stores only the id: its name is the reader's, so the
    // server has no display text to count. Its `text` is always null.
    case 'CHANNEL_MENTION':
      return span.text ?? '';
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
