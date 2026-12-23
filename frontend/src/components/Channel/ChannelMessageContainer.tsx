import React, { useLayoutEffect, useState, useCallback, useEffect, useMemo, useRef } from "react";
import { useRegisterConversation, type ConversationTarget } from "../../contexts/ShortcutsContext";
import { Box, Typography, Paper, IconButton, Tooltip, Badge, Drawer } from "@mui/material";
import useMediaQuery from "@mui/material/useMediaQuery";
import SearchIcon from "@mui/icons-material/Search";
import PushPinIcon from "@mui/icons-material/PushPin";
import LockIcon from "@mui/icons-material/Lock";
import MessageContainerWrapper from "../Message/MessageContainerWrapper";
import MemberListContainer from "../Message/MemberListContainer";
import { MemberListDrawerButton } from "../Message/MemberListDrawerButton";
import MessageSearch from "../Message/MessageSearch";
import { MessageSearchPanel } from "../Message/MessageSearchPanel";
import { DockedSidePanel, DOCKED_PANEL_ATTR, type DockedPanelKind } from "./DockedSidePanel";
import { PinnedMessagesPanel } from "../Moderation";
import { ThreadPanel } from "../Thread";
import { useParams, useSearchParams } from "react-router-dom";
import { readThreadParam, THREAD_PARAM } from "../../data/chat/threadParam";
import { useChannelChat } from "../../data/chat/useChannelChat";
import { useMessageFileUpload } from "../../hooks/useMessageFileUpload";
import { useNotification } from "../../contexts/NotificationContext";
import { useQuery } from "@tanstack/react-query";
import { channelsControllerFindOneOptions } from "../../api-client/@tanstack/react-query.gen";
import { useCurrentUser } from "../../hooks/useCurrentUser";
import ChannelNotificationMenu from "./ChannelNotificationMenu";
import { useAutoMarkNotificationsRead } from "../../hooks/useAutoMarkNotificationsRead";
import { setShownThread } from "../../utils/activeContextTracking";
import { useThreadPanel } from "../../contexts/ThreadPanelContext";
import { useVoice, VoiceSessionType } from "../../contexts/VoiceContext";
import { VOICE_BAR_HEIGHT, CHAT_COLUMN_MIN_WIDTH } from "../../constants/layout";
import { DEVICE_BREAKPOINTS } from "../../utils/breakpoints";
import { useResponsive } from "../../hooks/useResponsive";
import { navigateAfterOverlays, useOverlayHistory } from "../../hooks/useOverlayHistory";
import type { Message } from "../../types/message.type";

interface ChannelMessageContainerProps {
  channelId: string;
  /** Hide the built-in header (for mobile which has its own app bar) */
  hideHeader?: boolean;
  /** Optional communityId prop (for mobile where useParams is unavailable) */
  communityId?: string;
}

const ChannelMessageContainer: React.FC<ChannelMessageContainerProps> = ({
  channelId,
  hideHeader = false,
  communityId: communityIdProp,
}) => {
  const { user } = useCurrentUser();
  const authorId = user?.id || "";

  const { isConnected: voiceConnected } = useVoice();
  // Phone: the thread is a full-screen layer. Touch layouts: back closes the
  // thread / pinned layer before leaving the channel. (Both are false on
  // Electron, which always uses the desktop layout.)
  const { isMobile, shouldUseTouchUI } = useResponsive();

  // Wide desktop (>= 1200px, web or Electron): threads, pins and search open
  // in a docked, non-modal side panel next to the messages. Narrower desktop
  // windows (Electron down to its 820px minimum) keep the drawers / popover:
  // the rail, channel list and a 400px panel would squeeze the chat column
  // under ~400px. The phone / tablet layouts (hideHeader) never dock.
  const isWideViewport = useMediaQuery(`(min-width: ${DEVICE_BREAKPOINTS.DESKTOP}px)`);
  const docked = isWideViewport && !isMobile && !hideHeader;

  // Get communityId from props (mobile) or URL params (desktop)
  const { communityId: communityIdParam } = useParams<{
    communityId: string;
  }>();
  const communityId = communityIdProp || communityIdParam;

  const { showNotification } = useNotification();
  const { handleSendMessage } = useMessageFileUpload({
    contextType: VoiceSessionType.Channel,
    contextId: channelId,
    authorId,
    onError: (message) => showNotification(message, "error"),
  });

  // The element that opened the docked panel, to return focus to on close.
  // Swapping content from inside the panel (a pinned thread reply opening its
  // thread) keeps the original trigger.
  const panelTriggerRef = useRef<HTMLElement | null>(null);
  // The thread's parent message, the fallback focus target when the trigger
  // is gone (e.g. "Reply in thread" in the message menu, which unmounts).
  const threadParentIdRef = useRef<string | null>(null);
  const chatColumnRef = useRef<HTMLDivElement>(null);
  const rememberPanelTrigger = useCallback(() => {
    const active = document.activeElement;
    if (active instanceof HTMLElement && active !== document.body && !active.closest(`[${DOCKED_PANEL_ATTR}]`)) {
      panelTriggerRef.current = active;
    }
  }, []);

  // Search state: a popover in narrow windows, the docked panel when wide.
  const [searchAnchorEl, setSearchAnchorEl] = useState<HTMLElement | null>(null);
  const [searchPanelOpen, setSearchPanelOpen] = useState(false);
  const handleSearchClose = () => {
    setSearchAnchorEl(null);
  };
  const closeSearchPanel = useCallback(() => setSearchPanelOpen(false), []);

  // Pinned messages state
  const [pinnedPanelOpen, setPinnedPanelOpen] = useState(false);

  // Thread state
  const { openThreadId, openThread, closeThread } = useThreadPanel();
  const [threadParentMessage, setThreadParentMessage] = useState<Message | null>(null);
  const [pendingThreadParentId, setPendingThreadParentId] = useState<string | null>(null);

  // `?thread=<id>` (the new shell's open thread, and links to one) opens that thread once its parent is in the
  // loaded messages (the pinned-thread-reply path below); closing a thread drops the param again.
  const [searchParams, setSearchParams] = useSearchParams();
  const threadParam = readThreadParam(searchParams);
  const threadParamRef = useRef(threadParam);
  threadParamRef.current = threadParam;
  // Drops the param once any overlay entry (the touch layout's thread layer) has unwound: a replace before the
  // overlay's own back() lands would rewrite the overlay entry, and the back() would then land on the entry that
  // still names the thread, reopening it.
  // Through a ref: `setSearchParams` changes with every search change, which must not re-render the message rows.
  const setSearchParamsRef = useRef(setSearchParams);
  setSearchParamsRef.current = setSearchParams;
  const dropThreadParam = useCallback(() => {
    navigateAfterOverlays(() =>
      setSearchParamsRef.current((params) => {
        const next = new URLSearchParams(params);
        next.delete(THREAD_PARAM);
        return next;
      }, { replace: true }),
    );
  }, []);
  // The thread the URL named that was just closed: not opened again until the param changes.
  const closedThreadRef = useRef<string | null>(null);

  // One side panel at a time: opening one swaps out the others.
  const handleOpenThread = useCallback((message: Message) => {
    rememberPanelTrigger();
    // Another thread than the one the URL names: the URL no longer names the open thread.
    if (threadParamRef.current && threadParamRef.current !== message.id) dropThreadParam();
    setPendingThreadParentId(null);
    setPinnedPanelOpen(false);
    setSearchPanelOpen(false);
    setThreadParentMessage(message);
    threadParentIdRef.current = message.id;
    openThread(message.id);
  }, [openThread, rememberPanelTrigger, dropThreadParam]);

  // The pending parent came from the URL (not a pinned reply's click): given up once the loaded window lacks it.
  const pendingFromUrlRef = useRef(false);
  useEffect(() => {
    if (threadParam !== closedThreadRef.current) closedThreadRef.current = null;
    if (threadParam && threadParam !== closedThreadRef.current) {
      pendingFromUrlRef.current = true;
      setPendingThreadParentId(threadParam);
    }
  }, [threadParam]);

  const handleCloseThread = useCallback(() => {
    closeThread();
    setThreadParentMessage(null);
  }, [closeThread]);

  // A thread that was open closed (its own Back or Close, the channel's Esc): the URL no longer names it.
  const threadWasOpenRef = useRef(false);
  const lastOpenThreadIdRef = useRef<string | null>(null);
  useEffect(() => {
    if (openThreadId) {
      threadWasOpenRef.current = true;
      lastOpenThreadIdRef.current = openThreadId;
      return;
    }
    if (!threadWasOpenRef.current) return;
    threadWasOpenRef.current = false;
    // Only the thread that was open: a link to another thread followed meanwhile keeps its param.
    if (threadParam && threadParam === lastOpenThreadIdRef.current) {
      closedThreadRef.current = threadParam;
      dropThreadParam();
    }
  }, [openThreadId, threadParam, dropThreadParam]);

  const threadOpen = !!openThreadId && !!threadParentMessage;
  // Tells the alerts which thread is open: the URL does not name one opened by a click. The drawer covers the
  // channel only on phones.
  const shownThreadId = threadOpen ? threadParentMessage.id : null;
  useLayoutEffect(() => {
    setShownThread({ channelId, threadId: shownThreadId, threadCovers: shownThreadId !== null && isMobile });
    return () => setShownThread(null);
  }, [channelId, shownThreadId, isMobile]);
  // Back closes a modal layer on touch layouts; the docked panel isn't a layer.
  useOverlayHistory(threadOpen, handleCloseThread, { enabled: shouldUseTouchUI && !docked });
  const closePinnedPanel = useCallback(() => setPinnedPanelOpen(false), []);
  useOverlayHistory(pinnedPanelOpen, closePinnedPanel, { enabled: shouldUseTouchUI && !docked });

  const togglePinnedPanel = () => {
    if (docked && pinnedPanelOpen) {
      setPinnedPanelOpen(false);
      return;
    }
    rememberPanelTrigger();
    if (threadOpen) handleCloseThread();
    setSearchPanelOpen(false);
    setPinnedPanelOpen(true);
  };

  const handleSearchButton = (event: React.MouseEvent<HTMLElement>) => {
    if (!docked) {
      setSearchAnchorEl(event.currentTarget);
      return;
    }
    if (searchPanelOpen) {
      setSearchPanelOpen(false);
      return;
    }
    rememberPanelTrigger();
    if (threadOpen) handleCloseThread();
    setPinnedPanelOpen(false);
    setSearchPanelOpen(true);
  };

  // Threads and the pinned list belong to one channel: close them when the
  // channel changes (this component stays mounted across channel switches).
  // Search stays open: its "All Channels" results lead to other channels.
  const [prevChannelId, setPrevChannelId] = useState(channelId);
  if (prevChannelId !== channelId) {
    setPrevChannelId(channelId);
    setPinnedPanelOpen(false);
    setThreadParentMessage(null);
    setPendingThreadParentId(null);
  }
  const lastChannelRef = useRef(channelId);
  useEffect(() => {
    if (lastChannelRef.current === channelId) return;
    lastChannelRef.current = channelId;
    closeThread();
  }, [channelId, closeThread]);

  const dockedPanel: DockedPanelKind | null = !docked
    ? null
    : threadOpen
      ? "thread"
      : pinnedPanelOpen
        ? "pins"
        : searchPanelOpen
          ? "search"
          : null;

  // Esc (global shortcut, focus outside the panel): close the docked panel
  // if one is open, otherwise mark the channel read.
  const shortcutTarget = useMemo<ConversationTarget>(
    () => ({
      kind: "channel",
      id: channelId,
      closeDockedPanel: () => {
        if (dockedPanel === "thread") handleCloseThread();
        else if (dockedPanel === "pins") setPinnedPanelOpen(false);
        else if (dockedPanel === "search") setSearchPanelOpen(false);
        else return false;
        return true;
      },
    }),
    [channelId, dockedPanel, handleCloseThread],
  );
  useRegisterConversation(shortcutTarget);

  // Return focus when the docked panel closes, if focus went with it (to
  // <body>); a channel switch that closed it leaves focus alone. Focus goes to
  // the trigger; if that's gone, to the thread's parent message row; if that
  // isn't rendered either, to the composer.
  const prevDockedPanelRef = useRef(dockedPanel);
  useEffect(() => {
    const wasOpen = prevDockedPanelRef.current;
    prevDockedPanelRef.current = dockedPanel;
    if (!wasOpen || dockedPanel) return;
    const trigger = panelTriggerRef.current;
    panelTriggerRef.current = null;
    const active = document.activeElement;
    if (active && active !== document.body) return;
    if (trigger?.isConnected) {
      trigger.focus();
      return;
    }
    const column = chatColumnRef.current;
    if (!column) return;
    const parentId = wasOpen === "thread" ? threadParentIdRef.current : null;
    const row = parentId
      ? Array.from(column.querySelectorAll<HTMLElement>("[data-message-id]"))
          .find((el) => el.dataset.messageId === parentId)
          ?.querySelector<HTMLElement>("[data-row-focus-target]")
      : null;
    const composer = column.querySelector<HTMLElement>(
      '[data-composer-layout] textarea:not([aria-hidden="true"])',
    );
    (row ?? composer)?.focus();
  }, [dockedPanel]);

  // Fetch channel data for header
  const { data: channel } = useQuery(channelsControllerFindOneOptions({ path: { id: channelId } }));

  // Auto-mark notifications as read when viewing this channel
  useAutoMarkNotificationsRead({
    contextType: VoiceSessionType.Channel,
    contextId: channelId,
  });

  const { pinnedMessages, userMentions, channelMentions, messagesHookResult, jumpToPinnedMessage } = useChannelChat(
    channelId,
    communityId,
    { onPinnedThreadReply: setPendingThreadParentId },
  );

  // When a pinned thread reply is clicked, we jump to the parent and then open the thread
  useEffect(() => {
    if (!pendingThreadParentId) return;
    const parentMsg = messagesHookResult.messages.find((m: Message) => m.id === pendingThreadParentId);
    // A message that is itself a thread reply is no thread: treated like a link that cannot be loaded.
    if (parentMsg && parentMsg.parentMessageId == null) {
      pendingFromUrlRef.current = false;
      handleOpenThread(parentMsg);
      setPendingThreadParentId(null);
      return;
    }
    // A link to a thread whose parent is not in the loaded window (no jump to it pending): the old chat cannot open
    // it, so stop waiting instead of opening it out of the blue later.
    if (
      pendingFromUrlRef.current &&
      (parentMsg || (!messagesHookResult.isLoading &&
      !messagesHookResult.isJumpPending &&
      !searchParams.has("highlight")))
    ) {
      pendingFromUrlRef.current = false;
      setPendingThreadParentId(null);
    }
  }, [pendingThreadParentId, messagesHookResult.messages, messagesHookResult.isLoading, messagesHookResult.isJumpPending, searchParams, handleOpenThread]);

  // A pinned message was clicked: jump to it. The drawer closes; the docked
  // panel stays open so you can go through several pins. A pinned thread
  // reply jumps to its parent and then opens the thread (swapping the panel).
  const handlePinnedMessageClick = (messageId: string) => {
    if (!docked) setPinnedPanelOpen(false);
    // On touch layouts the open panel owns the current history entry
    // (useOverlayHistory); replace it so back doesn't land on a dead entry.
    const navOptions = { replace: shouldUseTouchUI && !docked };
    jumpToPinnedMessage(messageId, navOptions);
  };

  // Create member list component for the channel
  const memberListComponent = (
    <MemberListContainer
      contextType={VoiceSessionType.Channel}
      contextId={channelId}
      communityId={communityId}
      isPrivate={channel?.isPrivate}
    />
  );

  return (
    <Box sx={{ display: 'flex', flexDirection: 'column', height: '100%', width: '100%' }}>
      {/* Channel Header - hidden on mobile which has its own app bar */}
      {!hideHeader && (
        <Paper
          elevation={0}
          sx={{
            borderBottom: 1,
            borderColor: 'divider',
            px: 2,
            py: 1,
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
          }}
        >
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 0.75, minWidth: 0 }}>
            <Typography variant="h6" noWrap sx={{ fontWeight: 600 }}>
              # {channel?.name || 'Channel'}
            </Typography>
            {channel?.isPrivate && (
              <LockIcon
                aria-label="Private channel"
                titleAccess="Private channel"
                sx={{ fontSize: 'icon.lg', color: 'text.secondary', flexShrink: 0 }}
              />
            )}
          </Box>
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
            <Tooltip title={`Pinned messages (${pinnedMessages.length})`}>
              <IconButton
                size="small"
                onClick={togglePinnedPanel}
                aria-expanded={docked ? dockedPanel === "pins" : undefined}
              >
                <Badge badgeContent={pinnedMessages.length} color="primary" max={99}>
                  <PushPinIcon fontSize="small" />
                </Badge>
              </IconButton>
            </Tooltip>
            <Tooltip title="Search messages">
              <IconButton
                size="small"
                onClick={handleSearchButton}
                aria-expanded={docked ? dockedPanel === "search" : undefined}
              >
                <SearchIcon fontSize="small" />
              </IconButton>
            </Tooltip>
            <ChannelNotificationMenu
              channelId={channelId}
              channelName={channel?.name}
            />
            <MemberListDrawerButton
              contextType={VoiceSessionType.Channel}
              contextId={channelId}
              communityId={communityId}
              isPrivate={channel?.isPrivate}
            />
          </Box>
        </Paper>
      )}

      {/* Message Search Popover (narrow desktop windows) */}
      {!docked && (
        <MessageSearch
          channelId={channelId}
          communityId={communityId || ""}
          anchorEl={searchAnchorEl}
          onClose={handleSearchClose}
        />
      )}

      {/* Messages, and the docked side panel on wide desktop */}
      <Box sx={{ flex: 1, overflow: 'hidden', display: 'flex', minHeight: 0 }}>
        <Box ref={chatColumnRef} sx={{ flex: 1, minWidth: docked ? CHAT_COLUMN_MIN_WIDTH : 0, overflow: 'hidden' }}>
          <MessageContainerWrapper
            contextType={VoiceSessionType.Channel}
            contextId={channelId}
            communityId={communityId}
            useMessagesHook={() => messagesHookResult}
            userMentions={userMentions}
            channelMentions={channelMentions}
            onSendMessage={handleSendMessage}
            // The open side panel takes the member list's place (like Discord):
            // at 1200px there's no room for chat, members and the panel.
            memberListComponent={dockedPanel ? undefined : memberListComponent}
            placeholder={channel?.name ? `Message #${channel.name}` : "Message this channel"}
            emptyStateMessage="No messages yet. Start the conversation!"
            highlightMessageId={messagesHookResult.highlightMessageId}
            onOpenThread={handleOpenThread}
          />
        </Box>

        {dockedPanel && (
          <DockedSidePanel
            label={dockedPanel === "thread" ? "Thread" : dockedPanel === "pins" ? "Pinned messages" : "Search messages"}
            kind={dockedPanel}
            onClose={
              dockedPanel === "thread" ? handleCloseThread : dockedPanel === "pins" ? closePinnedPanel : closeSearchPanel
            }
          >
            {dockedPanel === "thread" && threadParentMessage && (
              <ThreadPanel
                key={threadParentMessage.id}
                parentMessage={threadParentMessage}
                channelId={channelId}
                communityId={communityId}
                docked
              />
            )}
            {dockedPanel === "pins" && (
              <PinnedMessagesPanel
                channelId={channelId}
                communityId={communityId || ""}
                onClose={closePinnedPanel}
                onMessageClick={handlePinnedMessageClick}
              />
            )}
            {dockedPanel === "search" && (
              <MessageSearchPanel
                channelId={channelId}
                communityId={communityId || ""}
                onClose={closeSearchPanel}
              />
            )}
          </DockedSidePanel>
        )}
      </Box>

      {/* Pinned Messages Drawer (narrow windows) */}
      <Drawer
        anchor="right"
        open={!docked && pinnedPanelOpen}
        onClose={() => setPinnedPanelOpen(false)}
        PaperProps={{
          sx: { width: 'min(360px, 100vw)' },
        }}
      >
        <PinnedMessagesPanel
          channelId={channelId}
          communityId={communityId || ""}
          onClose={() => setPinnedPanelOpen(false)}
          onMessageClick={handlePinnedMessageClick}
        />
      </Drawer>

      {/* Thread Panel Drawer (phone, tablet and narrow desktop windows) */}
      <Drawer
        anchor="right"
        open={!docked && threadOpen}
        onClose={handleCloseThread}
        PaperProps={{
          sx: {
            width: isMobile ? '100vw' : 'min(400px, 100vw)',
            height: 'var(--full-dvh, 100dvh)',
            overflow: 'hidden',
            paddingBottom: voiceConnected ? `${VOICE_BAR_HEIGHT}px` : 0,
          },
        }}
      >
        {!docked && threadParentMessage && (
          <ThreadPanel
            parentMessage={threadParentMessage}
            channelId={channelId}
            communityId={communityId}
            fullScreen={isMobile}
          />
        )}
      </Drawer>
    </Box>
  );
};

export default ChannelMessageContainer;
