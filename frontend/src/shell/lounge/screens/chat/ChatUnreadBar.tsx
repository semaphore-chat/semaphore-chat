/**
 * The conversation's unread bar (`Conversation.unreadBar`) with its words to a screen reader, and the Escape that goes
 * with the held divider: the key that marks a channel read also takes the bar and the divider away, in a DM too.
 */
import { useCallback, type JSX } from 'react';
import { ESCAPE_PRIORITY, UnreadBar, useAnnounce, useScreenEscape, useToasts } from '../../../../kit';
import type { Conversation, ConversationUnreadBar } from '../../../../data/chat/useConversation';
import { logger } from '../../../../utils/logger';
import { usePushToTalkKey } from '../../usePushToTalkKey';

/** What the failure toast calls the conversation. */
type Noun = 'channel' | 'conversation';

function useMarkRead(noun: Noun): (bar: ConversationUnreadBar) => void {
  const announce = useAnnounce();
  const toasts = useToasts();
  return useCallback(
    (bar) => {
      bar
        .onMarkRead()
        .then(() => announce('Marked as read'))
        .catch((error: unknown) => {
          logger.error('[ChatUnreadBar] Failed to mark as read:', error);
          void toasts.show({ tone: 'danger', message: `Couldn't mark the ${noun} as read` });
        });
    },
    [announce, toasts, noun],
  );
}

export function ChatUnreadBar({ bar, noun }: { bar: ConversationUnreadBar; noun: Noun }): JSX.Element {
  const markRead = useMarkRead(noun);
  return <UnreadBar label={bar.label} onJump={bar.onJump} onMarkRead={() => markRead(bar)} />;
}

/**
 * Escape's step for the screen: with the bar up it is Mark as read, else it only takes the held divider away. Before
 * the frame's "mark the channel read" step, and not consuming the key, so that step still runs.
 */
export function useUnreadEscape({ conversation, noun, enabled }: {
  conversation: Pick<Conversation, 'unreadBar' | 'clearDivider'>;
  noun: Noun;
  /** Off while Escape belongs to something else on the screen (a thread beside the chat, a call over it). */
  enabled: boolean;
}): void {
  const markRead = useMarkRead(noun);
  const { isPressed: isPttPress } = usePushToTalkKey();
  useScreenEscape(() => {
    if (!enabled || isPttPress()) return false;
    if (conversation.unreadBar) markRead(conversation.unreadBar);
    else conversation.clearDivider?.();
    return false;
  }, ESCAPE_PRIORITY.conversation - 1);
}
