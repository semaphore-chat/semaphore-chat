/**
 * `MessageListCore` with the plainest rows that still honour its row contract, so the scroll, focus and grouping
 * rules are tested without a screen's own row.
 */
import { forwardRef, useCallback } from 'react';
import MessageListCore, {
  type MessageListCoreHandle,
  type MessageListCoreProps,
  type MessageRowContext,
} from '../../features/chat/MessageListCore';
import type { Message } from '../../types/message.type';
import { formatDaySeparator } from '../../utils/messageTime';

export type PlainMessageListProps = Omit<
  MessageListCoreProps,
  'renderRow' | 'renderLoadingOlder' | 'renderLoadingNewer' | 'renderLoadFailed'
>;

const bar = (edge: 'top' | 'bottom', testId: string) => (
  <div aria-hidden="true" data-testid={testId} style={{ position: 'absolute', left: 0, right: 0, [edge]: 0, height: 2, pointerEvents: 'none' }} />
);
const renderLoadingOlder = () => bar('top', 'load-older-progress');
const renderLoadingNewer = () => bar('bottom', 'load-newer-progress');
const renderLoadFailed = (edge: 'top' | 'bottom', retry: () => void) => (
  <div role="alert">
    {edge === 'top' ? "Couldn't load older messages" : "Couldn't load newer messages"}
    <button onClick={retry}>Try again</button>
  </div>
);

const PlainMessageList = forwardRef<MessageListCoreHandle, PlainMessageListProps>((props, ref) => {
  const renderRow = useCallback(
    (message: Message, ctx: MessageRowContext) => (
      <>
        {ctx.showDaySeparator && (
          <div
            role="separator"
            aria-label={formatDaySeparator(message.sentAt)}
            title={new Date(message.sentAt).toLocaleDateString(undefined, { dateStyle: 'full' })}
          />
        )}
        {ctx.showUnreadDivider && <div data-testid="unread-divider">{ctx.unreadCount} new messages</div>}
        {/* The row's roving Tab stop, as a screen's row has it. */}
        {/* eslint-disable-next-line jsx-a11y/no-static-element-interactions */}
        <div
          data-testid={`msg-${message.id}`}
          data-grouped={ctx.grouped ? 'true' : 'false'}
          data-day-shown-above={ctx.dayShownAbove ? 'true' : 'false'}
          data-row-focus-target="true"
          // eslint-disable-next-line jsx-a11y/no-noninteractive-tabindex
          tabIndex={ctx.isRovingFocused ? 0 : -1}
          onKeyDown={(event) => {
            if (event.target === event.currentTarget) ctx.onRovingKeyDown(event, ctx.index);
          }}
          onFocus={() => ctx.onRovingFocus(ctx.index)}
        >
          <span>{message.spans[0]?.text ?? `message-${message.id}`}</span>
        </div>
      </>
    ),
    [],
  );
  return (
    <MessageListCore
      ref={ref}
      {...props}
      renderRow={renderRow}
      renderLoadingOlder={renderLoadingOlder}
      renderLoadingNewer={renderLoadingNewer}
      renderLoadFailed={renderLoadFailed}
    />
  );
});

PlainMessageList.displayName = 'PlainMessageList';

export default PlainMessageList;
