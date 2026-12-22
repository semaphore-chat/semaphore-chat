/**
 * The chat list when the messages missed during a disconnect arrive (#839): they go in between the loaded ones and a
 * newest message that came in live, so neither the first row nor the last changes. A reader at the bottom stays there;
 * one who scrolled up stays put. `browser-tests/chat-reconnect.spec.ts` drives it.
 */
import { useState, type JSX } from 'react';
import MessageListCore from '../../features/chat/MessageListCore';
import { createMessage } from '../../__tests__/test-utils/factories';

export default { title: 'Shell / Chat list' };

const MESSAGES = Array.from({ length: 61 }, (_, i) =>
  createMessage({ id: `m-${i + 1}`, sentAt: new Date(Date.UTC(2026, 0, 1) + (i + 1) * 60_000).toISOString() }),
);
/** Loaded before the disconnect (1 to 30) and the live message after it (61). */
const BEFORE = [...MESSAGES.slice(0, 30), MESSAGES[60]];

export function MissedMessagesArrive(): JSX.Element {
  const [messages, setMessages] = useState(BEFORE);
  return (
    <div style={{ height: '100dvh', display: 'flex', flexDirection: 'column' }}>
      <button type="button" onClick={() => setMessages(MESSAGES)}>
        Deliver missed messages
      </button>
      <MessageListCore
        orderedMessages={messages}
        isLoadingMore={false}
        unreadCount={0}
        lastReadIndex={-1}
        renderRow={(message) => <p>message {message.id}</p>}
      />
    </div>
  );
}

/** Rows of uneven height, none of them the height the virtualiser guesses before it has measured them. */
const LONG = Array.from({ length: 200 }, (_, i) =>
  createMessage({ id: `l-${i + 1}`, sentAt: new Date(Date.UTC(2026, 0, 1) + (i + 1) * 60_000).toISOString() }),
);

/**
 * A long history whose older rows are not measured yet: a reader who starts scrolling up while the list is still
 * going to its newest message keeps the place they scroll to. `browser-tests/chat-reader-scrolls.spec.ts` drives it.
 */
export function LongHistory(): JSX.Element {
  const [count, setCount] = useState(LONG.length - 1);
  return (
    <div style={{ height: '100dvh', display: 'flex', flexDirection: 'column' }}>
      <button type="button" onClick={() => setCount(LONG.length)}>
        Receive a message
      </button>
      <MessageListCore
        orderedMessages={LONG.slice(0, count)}
        isLoadingMore={false}
        unreadCount={0}
        lastReadIndex={-1}
        renderRow={(message, { index }) => <p style={{ height: 30 + (index % 4) * 25 }}>message {message.id}</p>}
      />
    </div>
  );
}
