/**
 * ThreadPanel Component
 *
 * Side panel showing a thread's parent message and replies.
 * Users can read and add replies to the thread.
 *
 * `fullScreen` (phone): rendered as a full-screen layer with an app-bar style
 * header, a back arrow instead of the close X, 44px touch targets and
 * safe-area padding top and bottom. There the original message scrolls with
 * the replies (instead of staying pinned above them, as in the drawer) and
 * the thread opens at the top, so the first reply is never cut off under it.
 */

import React, { useEffect, useRef, useCallback } from "react";
import {
  Box,
  Typography,
  IconButton,
  Skeleton,
  Divider,
  Button,
  Tooltip,
} from "@mui/material";
import { useTheme, alpha } from "@mui/material/styles";
import CloseIcon from "@mui/icons-material/Close";
import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import ChatBubbleOutlineIcon from "@mui/icons-material/ChatBubbleOutline";
import NotificationsIcon from "@mui/icons-material/Notifications";
import NotificationsOffIcon from "@mui/icons-material/NotificationsOff";
import { Message } from "../../types/message.type";
import MessageComponent from "../Message/MessageComponent";
import ThreadMessageInput from "./ThreadMessageInput";
import { useThreadPanel } from "../../contexts/ThreadPanelContext";
import { useThreadConversation } from "../../data/chat/useThreadConversation";
import ListState from "../Common/ListState";
import { TOUCH_TARGETS } from "../../utils/breakpoints";
import { useResponsive } from "../../hooks/useResponsive";

interface ThreadPanelProps {
  parentMessage: Message;
  channelId?: string;
  directMessageGroupId?: string;
  communityId?: string;
  /** Phone: full-screen layer with a back button instead of a side drawer. */
  fullScreen?: boolean;
  /** Docked in the desktop side panel, which draws its own left border. */
  docked?: boolean;
}

const touchTarget = {
  minWidth: TOUCH_TARGETS.MINIMUM,
  minHeight: TOUCH_TARGETS.MINIMUM,
} as const;

/** How close to the bottom (px) still counts as reading the newest replies. */
const AT_END_PX = 40;

export const ThreadPanel: React.FC<ThreadPanelProps> = ({
  parentMessage,
  channelId,
  directMessageGroupId,
  communityId,
  fullScreen = false,
  docked = false,
}) => {
  const theme = useTheme();
  const messagesEndRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  // Whether new replies scroll into view: the reader is at the end, or asked for more (sent a reply, loaded a page).
  const atEndRef = useRef(true);
  // The sends and page loads still on their way: new replies are followed meanwhile.
  const asksRef = useRef(new Set<object>());
  const lastScrollTopRef = useRef(0);
  const parentMessageId = parentMessage.id;
  const { closeThread } = useThreadPanel();
  // Tablet keeps the side drawer, but it is still a touch layout: header
  // buttons need 44px targets there too.
  const { shouldUseTouchUI } = useResponsive();
  const touchHeader = fullScreen || shouldUseTouchUI;

  // Replies, the next page and the follow state: the shared thread model (data/chat/useThreadConversation).
  const { replies, continuationToken, isLoading, error, refetch, loadMore, isSubscribed, toggleSubscription } =
    useThreadConversation({ parentMessageId, parent: parentMessage });

  // The thread whose replies have loaded since it was opened, and how many
  // replies it had when this effect last looked.
  const openedThreadRef = useRef<string | null>(null);
  const seenReplyCountRef = useRef(0);

  // Scroll to bottom when new replies come in. On a phone the thread opens at
  // the top instead, on the original message and the first reply; the drawer
  // opens on the newest loaded reply, under its pinned original message.
  // A failed load does not count as opened: after Retry the replies arrive as
  // a first load, not as new replies. Only a change in the reply count
  // scrolls an opened thread, so crossing the phone breakpoint does not.
  useEffect(() => {
    if (openedThreadRef.current !== parentMessageId) {
      if (isLoading || error) return;
      openedThreadRef.current = parentMessageId;
      asksRef.current.clear();
      seenReplyCountRef.current = replies.length;
      const scroller = scrollRef.current;
      atEndRef.current =
        !fullScreen || !scroller || scroller.scrollHeight - scroller.clientHeight < AT_END_PX;
      if (fullScreen) return;
    } else if (replies.length === seenReplyCountRef.current) {
      return;
    }
    seenReplyCountRef.current = replies.length;
    // A reader who scrolled up is not moved, e.g. by replies missed during a disconnect (#839).
    if (!atEndRef.current && asksRef.current.size === 0) return;
    messagesEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [replies.length, isLoading, error, parentMessageId, fullScreen]);

  const handleClose = () => {
    closeThread();
  };

  // Follows the end while what the reader asked for is on its way (a sent reply can arrive before its ack). The
  // returned function settles it: a success leaves them following, a failure leaves them where they were.
  const followNext = useCallback(() => {
    const ask = {};
    asksRef.current.add(ask);
    return (succeeded: boolean) => {
      // Gone already if the reader scrolled up meanwhile: their scroll wins.
      if (asksRef.current.delete(ask) && succeeded) atEndRef.current = true;
    };
  }, []);

  const handleLoadMore = useCallback(() => {
    const done = followNext();
    void loadMore().then(done);
  }, [loadMore, followNext]);

  // Only scrolling up leaves the end: a smooth scroll on its way down has not.
  const handleScroll = (event: React.UIEvent<HTMLDivElement>) => {
    const { scrollTop, scrollHeight, clientHeight } = event.currentTarget;
    if (scrollHeight - scrollTop - clientHeight < AT_END_PX) atEndRef.current = true;
    else if (scrollTop < lastScrollTopRef.current) {
      atEndRef.current = false;
      asksRef.current.clear();
    }
    lastScrollTopRef.current = scrollTop;
  };

  const contextId = channelId || directMessageGroupId || "";

  // "Original message" block: pinned above the replies in the drawer; on a
  // phone it scrolls with them (see the replies scroller below).
  const originalMessage = (
    <Box
      data-testid="thread-original-message"
      sx={{
        p: 2,
        flexShrink: 0,
        backgroundColor: alpha(theme.palette.primary.main, 0.04),
        borderBottom: 1,
        borderColor: "divider",
      }}
    >
      <Typography variant="caption" color="text.secondary" sx={{ mb: 1, display: "block" }}>
        Original message
      </Typography>
      <MessageComponent
        message={parentMessage}
        contextId={contextId}
        communityId={communityId}
        isThreadParent
      />
    </Box>
  );

  const replyList = (
    <>
      {/* Load more button */}
      {continuationToken && (
        <Box sx={{ textAlign: "center", py: 1 }}>
          <Button
            size="small"
            onClick={handleLoadMore}
            disabled={isLoading}
          >
            Load more replies
          </Button>
        </Box>
      )}

      <ListState
        isLoading={isLoading}
        error={error}
        onRetry={() => void refetch()}
        isEmpty={replies.length === 0}
        size="compact"
        errorTitle="Couldn't load replies"
        skeleton={
          <Box sx={{ p: 2 }} role="progressbar" aria-label="Loading replies" aria-busy="true">
            {[1, 2, 3].map((i) => (
              <Box key={i} sx={{ mb: 2 }}>
                <Skeleton variant="rectangular" height={60} sx={{ borderRadius: 1 }} />
              </Box>
            ))}
          </Box>
        }
        empty={
          <Box
            sx={{
              display: "flex",
              flexDirection: "column",
              alignItems: "center",
              justifyContent: "center",
              py: 4,
              px: 2,
            }}
          >
            <ChatBubbleOutlineIcon sx={{ fontSize: 'icon.5xl', color: "text.disabled", mb: 2 }} />
            <Typography variant="body2" color="text.secondary" textAlign="center">
              No replies yet
            </Typography>
            <Typography variant="caption" color="text.secondary" textAlign="center">
              Be the first to reply to this message
            </Typography>
          </Box>
        }
      >
        {replies.map((reply, index) => (
          <React.Fragment key={reply.id}>
            {index > 0 && <Divider sx={{ my: 1 }} />}
            <MessageComponent
              message={reply}
              contextId={contextId}
              communityId={communityId}
              isThreadReply
            />
          </React.Fragment>
        ))}
      </ListState>

      <div ref={messagesEndRef} />
    </>
  );

  const subscriptionLabel = isSubscribed ? "Turn off notifications" : "Get notified about replies";
  const subscriptionButton = (
    <Tooltip title={subscriptionLabel}>
      <IconButton
        size={touchHeader ? "medium" : "small"}
        onClick={toggleSubscription}
        aria-label={subscriptionLabel}
        sx={touchHeader ? touchTarget : undefined}
      >
        {isSubscribed ? (
          <NotificationsIcon fontSize="small" color="primary" />
        ) : (
          <NotificationsOffIcon fontSize="small" />
        )}
      </IconButton>
    </Tooltip>
  );

  return (
    <Box
      data-testid="thread-panel"
      data-variant={fullScreen ? "fullscreen" : docked ? "docked" : "drawer"}
      sx={{
        width: "100%",
        height: "100%",
        display: "flex",
        flexDirection: "column",
        overflow: "hidden",
        backgroundColor: theme.palette.background.canvas,
        ...(fullScreen
          ? { paddingTop: "env(safe-area-inset-top)" }
          : !docked && { borderLeft: `1px solid ${theme.palette.divider}` }),
      }}
    >
      {/* Header */}
      {fullScreen ? (
        <Box
          sx={{
            display: "flex",
            alignItems: "center",
            gap: 0.5,
            px: 0.5,
            minHeight: 56,
            flexShrink: 0,
            borderBottom: 1,
            borderColor: "divider",
            backgroundColor: theme.palette.background.paper,
          }}
        >
          <Tooltip title="Back">
            <IconButton onClick={handleClose} aria-label="Back" sx={touchTarget}>
              <ArrowBackIcon />
            </IconButton>
          </Tooltip>
          <Typography variant="h6" noWrap sx={{ flex: 1, minWidth: 0, fontWeight: 600 }}>
            Thread
          </Typography>
          {subscriptionButton}
        </Box>
      ) : (
        <Box
          sx={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            p: 2,
            flexShrink: 0,
            borderBottom: 1,
            borderColor: "divider",
            backgroundColor: theme.palette.background.paper,
          }}
        >
          <Box sx={{ display: "flex", alignItems: "center", gap: 1 }}>
            <ChatBubbleOutlineIcon sx={{ color: "primary.main" }} />
            <Typography variant="h6">Thread</Typography>
          </Box>
          <Box sx={{ display: "flex", alignItems: "center", gap: 0.5 }}>
            {subscriptionButton}
            <Tooltip title="Close thread">
              <IconButton
                size={touchHeader ? "medium" : "small"}
                onClick={handleClose}
                aria-label="Close thread"
                sx={touchHeader ? touchTarget : undefined}
              >
                <CloseIcon />
              </IconButton>
            </Tooltip>
          </Box>
        </Box>
      )}

      {/* Parent message: pinned above the replies in the drawer */}
      {!fullScreen && originalMessage}

      {/* Replies */}
      <Box
        data-testid="thread-scroll"
        ref={scrollRef}
        onScroll={handleScroll}
        sx={{
          flex: 1,
          minHeight: 0,
          overflowY: "auto",
          ...(!fullScreen && { p: 1 }),
        }}
      >
        {/* Phone: the original message scrolls with the replies, so it never
            covers the first one and a long one can't squeeze the list out. */}
        {fullScreen ? (
          <>
            {originalMessage}
            <Box sx={{ p: 1 }}>{replyList}</Box>
          </>
        ) : (
          replyList
        )}
      </Box>

      {/* Message Input */}
      <Box
        sx={{
          flexShrink: 0,
          ...(fullScreen && {
            paddingBottom: "env(safe-area-inset-bottom)",
            backgroundColor: theme.palette.background.paper,
          }),
        }}
      >
        <ThreadMessageInput
          parentMessageId={parentMessageId}
          communityId={communityId}
          channelId={channelId}
          onSend={followNext}
        />
      </Box>
    </Box>
  );
};

export default ThreadPanel;
