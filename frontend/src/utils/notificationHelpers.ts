import { stripBidiOverrides } from './bidi';
import type { Notification } from '../types/notification.type';

/** Author's display name, falling back to the username, then "Someone". */
export const getNotificationAuthorName = (notification: Notification): string =>
  notification.author?.displayName || notification.author?.username || 'Someone';

/** Extract plain text preview from message spans, truncated to 100 chars */
export const getMessagePreview = (notification: Notification): string => {
  if (!notification.message?.spans) return '';

  const text = notification.message.spans
    .filter((s) => s.type === 'PLAINTEXT')
    .map((s) => stripBidiOverrides(s.text || ''))
    .join('')
    .trim();

  return text.length > 100 ? text.substring(0, 100) + '...' : text;
};

/** A message's plain words (its PLAINTEXT spans) as one string, without bidi overrides: a desktop notification body. */
export const plainSpanText = (spans: readonly { type: string; text?: string | null }[]): string =>
  spans
    .filter((span) => span.type === 'PLAINTEXT')
    .map((span) => stripBidiOverrides(span.text ?? ''))
    .join('');
