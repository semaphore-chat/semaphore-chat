/**
 * The chat's message list: the shared scroll machine (`features/chat/MessageListCore`, the same one the old chat
 * uses) with kit rows. `renderRow` hands each row only scalars from the core's context (never the context
 * object), so `ChatRow`'s memo holds. Escape on a row moves focus to the composer's field.
 */
import { useCallback, type JSX } from 'react';
import MessageListCore, { type MessageRowContext } from '../../../../features/chat/MessageListCore';
import type { Conversation } from '../../../../data/chat/useConversation';
import type { Message } from '../../../../types/message.type';
import { renderPageFailed } from './pageFailed';
import { ChatRow } from './ChatRow';
import type { SeenBy } from '../../../../data/chat/seenBy';

export function ChatList({
  conversation,
  onEscapeToInput,
  seen = null,
}: {
  conversation: Conversation;
  onEscapeToInput?: () => void;
  /** A DM's "Seen by" (channels have none). */
  seen?: SeenBy | null;
}): JSX.Element {
  const renderRow = useCallback(
    (message: Message, ctx: MessageRowContext) => (
      <ChatRow
        message={message}
        index={ctx.index}
        grouped={ctx.grouped}
        dayShownAbove={ctx.dayShownAbove}
        showDaySeparator={ctx.showDaySeparator}
        showUnreadDivider={ctx.showUnreadDivider}
        isHighlighted={ctx.isHighlighted}
        seen={message.id === seen?.messageId ? seen : undefined}
        tabStop={ctx.isRovingFocused}
        onRovingKeyDown={ctx.onRovingKeyDown}
        onRovingFocus={ctx.onRovingFocus}
      />
    ),
    [seen],
  );
  return (
    <MessageListCore
      ref={conversation.listRef}
      orderedMessages={conversation.orderedMessages}
      renderRow={renderRow}
      renderLoadFailed={renderPageFailed}
      onEscapeToInput={onEscapeToInput}
      {...conversation.list}
    />
  );
}
