/**
 * The unread bar's rule and words (design guide, UnreadBar): it shows while the first unread message, the one under
 * the unread divider, is above the view or not loaded, until the divider has been on screen.
 *
 * Headless: no UI imports.
 */
import { formatListTime } from '../../utils/messageTime';

/** Where the unread divider's row is, against the list's view. */
export type DividerPosition = 'above' | 'visible' | 'below';

export interface UnreadBarState {
  /** Unread messages when the conversation opened (0: nothing held). */
  count: number;
  /** Index of the last read message in the loaded list, oldest first; -1 when it is not loaded. */
  lastReadIndex: number;
  /** Loaded messages. */
  length: number;
  /** The list's last word on the divider; null before its first. */
  position: DividerPosition | null;
  /** The divider has been on screen. */
  seen: boolean;
}

export function unreadBarShown({ count, lastReadIndex, length, position, seen }: UnreadBarState): boolean {
  if (count <= 0 || length === 0 || seen) return false;
  if (lastReadIndex === -1) return true;
  return lastReadIndex + 1 < length && position === 'above';
}

/** "12 new messages since 3:42 PM"; without the time when the first unread message is not loaded. */
export function unreadBarLabel(count: number, since?: string, now?: Date, locale?: string): string {
  const messages = `${count} new ${count === 1 ? 'message' : 'messages'}`;
  if (since === undefined) return messages;
  // Inside a sentence, unlike in a list's time column.
  return `${messages} since ${formatListTime(since, now, locale).replace(/^Yesterday$/, 'yesterday')}`;
}
