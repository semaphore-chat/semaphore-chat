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
