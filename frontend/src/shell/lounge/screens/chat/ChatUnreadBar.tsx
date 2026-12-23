/**
 * The conversation's unread bar (`Conversation.unreadBar`) with its words to a screen reader and its Escape: the
 * key that marks a channel read also takes the bar and the divider away, in a DM too.
 */
import type { JSX } from 'react';
import { ESCAPE_PRIORITY, UnreadBar, useAnnounce, useScreenEscape } from '../../../../kit';
import type { ConversationUnreadBar } from '../../../../data/chat/useConversation';
import { logger } from '../../../../utils/logger';

export function ChatUnreadBar({ bar, escape = true }: {
  bar: ConversationUnreadBar;
  /** Off while Escape belongs to something else on the screen (a thread beside the chat, a call over it). */
  escape?: boolean;
}): JSX.Element {
  const announce = useAnnounce();
  const markRead = () => {
    bar
      .onMarkRead()
      .then(() => announce('Marked as read'))
      .catch((error: unknown) => logger.error('[ChatUnreadBar] Failed to mark as read:', error));
  };
  // Before the frame's "mark the channel read" step, and not consuming the key, so that step still runs.
  useScreenEscape(() => {
    if (!escape) return false;
    markRead();
    return false;
  }, ESCAPE_PRIORITY.conversation - 1);
  return <UnreadBar label={bar.label} onJump={bar.onJump} onMarkRead={markRead} />;
}
