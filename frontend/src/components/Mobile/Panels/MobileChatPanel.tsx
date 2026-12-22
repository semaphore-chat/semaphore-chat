/**
 * MobileChatPanel Component
 *
 * Chat view for channels and DMs.
 * Uses the new screen-based navigation with MobileAppBar.
 */

import React, { Suspense, lazy } from 'react';
import {
  Box,
  Menu,
  MenuItem,
  ListItemIcon,
  ListItemText,
  SwipeableDrawer,
  IconButton,
  Typography,
  Badge,
  Tooltip,
} from '@mui/material';
import {
  People as PeopleIcon,
  Settings as SettingsIcon,
  Close as CloseIcon,
  PushPin as PushPinIcon,
} from '@mui/icons-material';
import { useNavigate } from 'react-router-dom';
import { useQuery } from '@tanstack/react-query';
import {
  channelsControllerFindOneOptions,
  moderationControllerGetPinnedMessagesOptions,
} from '../../../api-client/@tanstack/react-query.gen';
import { useDmGroup } from '../../../hooks/useDmGroup';
import { useMobileNavigation } from '../Navigation/MobileNavigationContext';
import { useResponsive } from '../../../hooks/useResponsive';
import { useSwipeGesture } from '../../../hooks/useSwipeGesture';
import { isSwipeExemptTarget } from '../../../utils/swipeExempt';
import { BACK_SWIPE, TOUCH_TARGETS, getBackGestureEdgeZone } from '../../../utils/breakpoints';
import { useOverlayHistory } from '../../../hooks/useOverlayHistory';
import { getDmHeaderName } from '../../../utils/dmHelpers';
import { useCurrentUser } from '../../../hooks/useCurrentUser';
import { ChannelType } from '../../../types/channel.type';
import ChannelMessageContainer from '../../Channel/ChannelMessageContainer';
import DirectMessageContainer from '../../DirectMessages/DirectMessageContainer';
import { VoiceChannelJoinButton } from '../../Voice/VoiceChannelJoinButton';
import { VoiceChannelUserList } from '../../Voice/VoiceChannelUserList';
import { useVoiceConnection } from '../../../hooks/useVoiceConnection';
import { useStagePresence } from '../../../hooks/useStagePresence';
import { ErrorBoundary } from '../../ErrorBoundary';
import MobileAppBar from '../MobileAppBar';
import MemberListContainer from '../../Message/MemberListContainer';
import { PinnedMessagesPanel } from '../../Moderation';
import { VoiceSessionType } from '../../../contexts/VoiceContext';

// VideoTiles pulls in livekit-client runtime enums; lazy-load it so it's
// only fetched once the user is actually connected to this voice channel
// (see PR-11 bundle splitting).
const VideoTiles = lazy(() => import('../../Voice/VideoTiles').then((m) => ({ default: m.VideoTiles })));

interface MobileChatPanelProps {
  communityId?: string;
  channelId?: string;
  dmGroupId?: string;
  /** Tablet: the sidebar is always visible, so the app bar has no back button. */
  hideBack?: boolean;
}

/**
 * Chat panel - Shows messages for a selected channel or DM
 * Detail screen that slides in from the right
 */
export const MobileChatPanel: React.FC<MobileChatPanelProps> = ({
  communityId,
  channelId,
  dmGroupId,
  hideBack = false,
}) => {
  const { goBack, navigateToSearch } = useMobileNavigation();
  const navigate = useNavigate();
  const { shouldUseTouchUI, isMobile } = useResponsive();
  const { state: voiceState } = useVoiceConnection();
  const { user: currentUser } = useCurrentUser();

  // Fetch channel or DM data
  const { data: channel, isError: channelError } = useQuery({
    ...channelsControllerFindOneOptions({ path: { id: channelId || '' } }),
    enabled: !!channelId,
  });
  // Opened from the DM list, the cached list entry names the header at once.
  const { data: dmGroup, isError: dmGroupError } = useDmGroup(dmGroupId);

  const [menuAnchor, setMenuAnchor] = React.useState<null | HTMLElement>(null);
  const [showMemberDrawer, setShowMemberDrawer] = React.useState(false);
  const [showPinnedDrawer, setShowPinnedDrawer] = React.useState(false);

  // Hardware/browser back closes the members / pinned drawer before it
  // leaves the chat screen.
  const closeMemberDrawer = React.useCallback(() => setShowMemberDrawer(false), []);
  const closePinnedDrawer = React.useCallback(() => setShowPinnedDrawer(false), []);
  useOverlayHistory(showMemberDrawer, closeMemberDrawer, { enabled: shouldUseTouchUI });
  useOverlayHistory(showPinnedDrawer, closePinnedDrawer, { enabled: shouldUseTouchUI });

  // Fetch pinned messages count for badge
  const { data: pinnedMessages = [] } = useQuery({
    ...moderationControllerGetPinnedMessagesOptions({ path: { channelId: channelId || '' } }),
    enabled: !!channelId,
  });

  const isVoiceChannel = channel?.type === ChannelType.VOICE;
  const isConnectedToThisChannel =
    voiceState.isConnected && voiceState.currentChannelId === channelId;
  // On tablet this panel IS the stage for a joined voice channel, so report it
  // (like the desktop CommunityPage does) — the float card then hides instead
  // of repeating a tile over it. Phone keeps its own full-screen tile sheet.
  useStagePresence(isVoiceChannel && isConnectedToThisChannel && !isMobile);

  const handleMenuOpen = (event: React.MouseEvent<HTMLElement>) => {
    setMenuAnchor(event.currentTarget);
  };

  const handleMenuClose = () => {
    setMenuAnchor(null);
  };

  // Channels and group DMs have a member list; 1:1 DMs don't.
  const hasMemberList = !!channelId || !!dmGroup?.isGroup;

  const handleShowMembers = () => {
    setShowMemberDrawer(true);
    handleMenuClose();
  };

  // Community that owns this channel (prop takes precedence, fall back to the
  // channel's own communityId). Undefined for DMs.
  const effectiveCommunityId = communityId || channel?.communityId;

  // Message search is scoped to a community (this channel or all channels),
  // so it's offered in text channels only — not DMs or voice channels.
  const canSearch = !!channelId && channel?.type === ChannelType.TEXT && !!effectiveCommunityId;

  const handleChannelSettings = () => {
    handleMenuClose();
    if (effectiveCommunityId) {
      navigate(`/community/${effectiveCommunityId}/edit`);
    }
  };

  // Swipe navigation on the chat surface (touch UI only):
  //  - Swipe RIGHT on phone → go back (channel chat → channel list,
  //    dm-chat → dm list; both handled by the nav context's goBack()). On
  //    tablet the channel list is already visible in the split-view sidebar
  //    (TabletContentArea), so swipe-right must NOT navigate there.
  //  - Swipe LEFT → open the members drawer (channels + group DMs). Keeps
  //    working on tablet as well as phone.
  // Gestures starting within the edge back-gesture zone, on exempt content
  // (inputs, code blocks, horizontally scrollable widgets), or that are mostly
  // vertical (scrolling) are ignored. The SwipeableDrawers render in portals, so
  // touches on them never reach this surface.
  //
  // In a browser tab the edge zone belongs to the browser's own back gesture.
  // Installed as a PWA (standalone) there is none, so the dead zone is dropped
  // and a swipe from the very edge works as back.
  const backGestureEdgeZone = React.useMemo(() => getBackGestureEdgeZone(), []);

  // Drag-following back swipe (phone only; on tablet swipe-right isn't back).
  // The screen tracks the finger 1:1 via a direct style write on every
  // touchmove, so no React re-render per frame, then settles on release. The
  // transform is cleared entirely afterwards: a lingering transform would turn
  // this box into the containing block for position:fixed descendants.
  const swipeSurfaceRef = React.useRef<HTMLDivElement>(null);
  const dragAxis = React.useRef<'x' | 'y' | null>(null);
  const followBackSwipe = shouldUseTouchUI && isMobile;

  const handleSwipeProgress = React.useCallback((deltaX: number, deltaY: number) => {
    const el = swipeSurfaceRef.current;
    if (!el || !followBackSwipe) return;
    if (!dragAxis.current) {
      const absX = Math.abs(deltaX);
      const absY = Math.abs(deltaY);
      if (absX < BACK_SWIPE.AXIS_LOCK_DISTANCE && absY < BACK_SWIPE.AXIS_LOCK_DISTANCE) return;
      // Lock the axis once so a scroll never starts dragging the screen sideways.
      dragAxis.current = absX > absY * BACK_SWIPE.AXIS_RATIO ? 'x' : 'y';
    }
    if (dragAxis.current !== 'x') return;
    el.style.transition = 'none';
    el.style.transform = `translateX(${Math.max(0, deltaX)}px)`;
    // Leading-edge shadow so the screen reads as a sheet being pulled away.
    el.style.boxShadow = deltaX > 0 ? '-8px 0 16px rgba(0, 0, 0, 0.25)' : '';
  }, [followBackSwipe]);

  const handleSwipeEnd = React.useCallback(() => {
    dragAxis.current = null;
    const el = swipeSurfaceRef.current;
    if (!el || !el.style.transform) return;
    el.style.transition = `transform ${BACK_SWIPE.SETTLE_DURATION}ms ease-out`;
    el.style.transform = '';
    el.style.boxShadow = '';
  }, []);

  const { onTouchStart, onTouchMove, onTouchEnd, onTouchCancel } = useSwipeGesture({
    enabled: shouldUseTouchUI,
    // A gesture the drag locked as vertical (a scroll) never navigates back,
    // even if it drifts sideways before release.
    onSwipeRight: isMobile
      ? () => {
          if (dragAxis.current === 'y') return;
          goBack();
        }
      : undefined,
    onSwipeLeft: () => {
      if (hasMemberList) setShowMemberDrawer(true);
    },
    onProgress: handleSwipeProgress,
    onSwipeEnd: handleSwipeEnd,
    isExempt: isSwipeExemptTarget,
    ignoreEdgeSwipes: true,
    edgeZone: backGestureEdgeZone,
    // Require horizontal displacement to clearly dominate vertical so ordinary
    // vertical scrolling never navigates.
    directionRatio: 1.5,
  });
  const swipeHandlers = { onTouchStart, onTouchMove, onTouchEnd, onTouchCancel };

  // Undefined until the DM name can be told (see getDmHeaderName).
  const dmTitle = getDmHeaderName(dmGroup, currentUser?.id);

  // Determine title
  let title = '';
  if (channel) {
    const prefix = channel.type === ChannelType.VOICE ? '🔊 ' : '# ';
    title = `${prefix}${channel.name}`;
  } else if (dmTitle) {
    title = dmTitle;
  } else if (channelId && channelError) {
    // 403 / 404 / banned: the body explains; keep the app bar from going blank.
    title = 'Channel unavailable';
  } else if (dmGroupId && dmGroupError) {
    title = 'Conversation unavailable';
  }
  // A DM with no name yet (nothing cached and the request in flight, or the
  // current user still loading) gets a skeleton title rather than a blank or
  // made-up name.
  const titleLoading = !!dmGroupId && !dmTitle && !dmGroupError;

  // Render content based on channel type
  const renderContent = () => {
    if (isVoiceChannel) {
      if (isConnectedToThisChannel) {
        return (
          <Box sx={{ height: '100%', width: '100%' }}>
            <ErrorBoundary>
              <Suspense fallback={null}>
                <VideoTiles />
              </Suspense>
            </ErrorBoundary>
          </Box>
        );
      }

      return (
        <Box
          sx={{
            display: 'flex',
            flexDirection: 'column',
            alignItems: 'center',
            justifyContent: 'center',
            height: '100%',
            px: 3,
            py: 3,
            textAlign: 'center',
            gap: 3,
          }}
        >
          <Box sx={{ fontSize: 'icon.6xl' }}>🔊</Box>
          <Box>
            <Box sx={{ fontSize: 'scale.2xl', fontWeight: 600, mb: 1 }}>
              {channel?.name}
            </Box>
            <Box sx={{ color: 'text.secondary', mb: 3 }}>
              Voice channel
            </Box>
            {channel && <VoiceChannelJoinButton channel={channel} />}
          </Box>
          {/* Who's already in the channel. Phone only: on tablet the sidebar row lists them. */}
          {channel && isMobile && (
            <Box
              sx={{
                width: '100%',
                maxWidth: 360,
                textAlign: 'left',
                // Take whatever height is left (and scroll) rather than a fixed 300px cap.
                flex: '0 1 auto',
                minHeight: 0,
                display: 'flex',
                flexDirection: 'column',
              }}
            >
              <VoiceChannelUserList channel={channel} fill />
            </Box>
          )}
        </Box>
      );
    }

    // Text channel or DM
    if (dmGroupId) {
      return <DirectMessageContainer dmGroupId={dmGroupId} />;
    }
    const contextId = channelId || '';
    return <ChannelMessageContainer channelId={contextId} communityId={communityId} hideHeader />;
  };

  return (
    <Box
      ref={swipeSurfaceRef}
      data-testid="mobile-chat-swipe-surface"
      sx={{ height: '100%', display: 'flex', flexDirection: 'column' }}
    >
      {/* App bar with back button */}
      <MobileAppBar
        title={title}
        titleLoading={titleLoading}
        showBack={!hideBack}
        onBack={goBack}
        showSearch={canSearch}
        onSearchClick={() => {
          if (channelId && effectiveCommunityId) navigateToSearch(effectiveCommunityId, channelId);
        }}
        showMembers={channel?.type === ChannelType.TEXT || !!dmGroup?.isGroup}
        onMembersClick={handleShowMembers}
        showMore
        onMoreClick={handleMenuOpen}
        actions={
          <Menu
            anchorEl={menuAnchor}
            open={Boolean(menuAnchor)}
            onClose={handleMenuClose}
            anchorOrigin={{ vertical: 'bottom', horizontal: 'right' }}
            transformOrigin={{ vertical: 'top', horizontal: 'right' }}
          >
            {hasMemberList && (
              <MenuItem onClick={handleShowMembers}>
                <ListItemIcon>
                  <PeopleIcon fontSize="small" />
                </ListItemIcon>
                <ListItemText>View Members</ListItemText>
              </MenuItem>
            )}
            {channelId && (
              <MenuItem onClick={() => { setShowPinnedDrawer(true); handleMenuClose(); }}>
                <ListItemIcon>
                  <Badge badgeContent={pinnedMessages.length} color="primary" max={99}>
                    <PushPinIcon fontSize="small" />
                  </Badge>
                </ListItemIcon>
                <ListItemText>Pinned Messages</ListItemText>
              </MenuItem>
            )}
            {effectiveCommunityId && (
              <MenuItem onClick={handleChannelSettings}>
                <ListItemIcon>
                  <SettingsIcon fontSize="small" />
                </ListItemIcon>
                <ListItemText>Community Settings</ListItemText>
              </MenuItem>
            )}
          </Menu>
        }
      />

      {/* Content */}
      <Box
        sx={{ flex: 1, overflow: 'hidden' }}
        {...(shouldUseTouchUI ? swipeHandlers : {})}
      >
        {renderContent()}
      </Box>

      {/* Member drawer - slides in from right */}
      <SwipeableDrawer
        anchor="right"
        open={showMemberDrawer}
        onClose={() => setShowMemberDrawer(false)}
        onOpen={() => setShowMemberDrawer(true)}
        disableSwipeToOpen
        sx={{
          '& .MuiDrawer-paper': {
            width: 280,
            maxWidth: '85vw',
          },
        }}
      >
        <Box
          sx={{
            display: 'flex',
            flexDirection: 'column',
            height: '100%',
            pt: 'env(safe-area-inset-top)',
            pb: 'env(safe-area-inset-bottom)',
          }}
        >
          {/* Header */}
          <Box
            sx={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              px: 2,
              py: 0.5,
              minHeight: 56,
              borderBottom: 1,
              borderColor: 'divider',
            }}
          >
            <Typography variant="h6" sx={{ fontSize: 'scale.lg', fontWeight: 600 }}>
              Members
            </Typography>
            <Tooltip title="Close members">
              <IconButton
                onClick={() => setShowMemberDrawer(false)}
                size="small"
                aria-label="Close members"
                sx={{ minWidth: TOUCH_TARGETS.MINIMUM, minHeight: TOUCH_TARGETS.MINIMUM, mr: -1 }}
              >
                <CloseIcon />
              </IconButton>
            </Tooltip>
          </Box>

          {/* Member list */}
          <Box sx={{ flex: 1, overflow: 'auto' }}>
            {channelId && channel?.communityId && (
              <MemberListContainer
                contextType={VoiceSessionType.Channel}
                contextId={channelId}
                communityId={channel.communityId}
                isPrivate={channel.isPrivate}
                fullWidth
              />
            )}
            {dmGroupId && (
              <MemberListContainer
                contextType={VoiceSessionType.Dm}
                contextId={dmGroupId}
                fullWidth
              />
            )}
          </Box>
        </Box>
      </SwipeableDrawer>

      {/* Pinned messages drawer - slides in from right */}
      <SwipeableDrawer
        anchor="right"
        open={showPinnedDrawer}
        onClose={() => setShowPinnedDrawer(false)}
        onOpen={() => setShowPinnedDrawer(true)}
        disableSwipeToOpen
        sx={{
          '& .MuiDrawer-paper': {
            width: 320,
            maxWidth: '90vw',
          },
        }}
      >
        {channelId && channel?.communityId && (
          <PinnedMessagesPanel
            channelId={channelId}
            communityId={channel.communityId}
            onClose={() => setShowPinnedDrawer(false)}
          />
        )}
      </SwipeableDrawer>
    </Box>
  );
};
