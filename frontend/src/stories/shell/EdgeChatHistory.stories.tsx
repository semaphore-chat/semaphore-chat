/**
 * Chat content edge cases — long history (400 messages, real cursor
 * pagination) with the last-read point ~340 messages back.
 *
 * A page of history still loading, at either edge of the list.
 */
import React from 'react';
import { defineScreen } from '../fixtures/screenStory';
import {
  edgeChatScenario,
  chatHandlers,
  channelPath,
  historyChannel,
  historyLastReadId,
  historyUnreadCount,
  useDriver,
  hangingPageLoads,
  messageListSteady,
  scrollMessageListToLoad,
} from '../fixtures/edge/chat';

const unread = [{ channelId: historyChannel.id, unreadCount: historyUnreadCount, lastReadMessageId: historyLastReadId }];
const FIRST_UNREAD_ID = 'edge-chat-history-61';

/** Scrolled to the top of the latest page, waiting on the next older page. */
const ScrollToTopAfterLoad: React.FC = () => {
  // Waits on the list's state rather than a fixed wait(); fast polling keeps
  // the steps quick (the capture waits for the driver either way).
  useDriver([messageListSteady(), scrollMessageListToLoad('top')], { pollMs: 50 });
  return null;
};

/** Loading an older page while scrolled to the top: a thin bar on the list's top edge, the rows don't move. */
export const LoadingOlderPage = defineScreen(edgeChatScenario, channelPath(historyChannel), {
  extraHandlers: [hangingPageLoads('older'), ...chatHandlers(edgeChatScenario, { unread })],
  overlay: <ScrollToTopAfterLoad />,
});

/** Scrolled to the bottom of an anchored window, waiting on the next newer page. */
const ScrollToBottomAfterJump: React.FC = () => {
  useDriver([messageListSteady(), scrollMessageListToLoad('bottom')], { pollMs: 50 });
  return null;
};

/** Loading a newer page at the bottom of a deep-linked (anchored) window: a thin bar on the list's bottom edge. */
export const LoadingNewerPage = defineScreen(edgeChatScenario, `${channelPath(historyChannel)}?highlight=${FIRST_UNREAD_ID}`, {
  extraHandlers: [hangingPageLoads('newer'), ...chatHandlers(edgeChatScenario, { unread })],
  overlay: <ScrollToBottomAfterJump />,
});
