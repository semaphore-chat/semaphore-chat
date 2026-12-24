import React, { Suspense, useEffect, useState } from 'react';
import { Outlet } from 'react-router-dom';
import { useQuery } from '@tanstack/react-query';
import { instanceControllerGetPublicSettingsOptions } from '../api-client/@tanstack/react-query.gen';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { useVoiceRecovery } from '../hooks/useVoiceRecovery';
import { useVoiceForegroundResync } from '../hooks/useVoiceForegroundResync';
import { useThemeSync } from '../hooks/useThemeSync';
import { useAppBadge } from '../hooks/useAppBadge';
import { usePushResync } from '../hooks/usePushResync';
import { useDesktopSignInNotice } from '../hooks/useDesktopSignInNotice';
import { useRecordConnectionHistory } from '../data/connection';
import { LayoutProviders } from '../components/LayoutProviders';
import { VoiceSessionLayer } from '../components/Voice/VoiceSessionLayer';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { AppLoadingFallback, LoadFailedScreen } from '../components/AppErrorFallback';
import { RouteErrorBoundary } from '../components/RouteErrorBoundary';
import { useCallUnderway } from '../hooks/useCallUnderway';
import { CALL_RELOAD_WARNING } from '../utils/callReloadWarning';
import type { LoungeChoice } from './chooseShell';
import { useShellChoice } from './useShellChoice';
import { useTrackViewedConversation } from './useTrackViewedConversation';
import { noteVoiceChannels } from './voiceChannelMemory';
import { VoiceSessionType } from '../contexts/VoiceContext';
import { loadLoungeRoot } from './loungeRootChunk';
import { currentLoungeRoot, renewLoungeRoot } from './loungeRootLazy';

/**
 * The shell below the voice layer, with its own boundary and Suspense: a crash, a failed chunk
 * or a slow one never reaches the call.
 */
const LoungeShell: React.FC<{ choice: LoungeChoice }> = ({ choice }) => {
  const inCall = useCallUnderway();
  const [Root, setRoot] = useState(currentLoungeRoot);
  return (
    <ErrorBoundary
      fallback={(_error, reset) => (
        <LoadFailedScreen
          inCall={inCall}
          load={loadLoungeRoot}
          onLoaded={() => {
            setRoot(() => renewLoungeRoot());
            reset();
          }}
        />
      )}
    >
      <Suspense fallback={<AppLoadingFallback />}>
        <Root choice={choice} />
      </Suspense>
    </ErrorBoundary>
  );
};

/** A page without the shell (a debug page): its own boundary and Suspense, so neither reaches the call. */
const BarePage: React.FC = () => {
  const inCall = useCallUnderway();
  return (
    <RouteErrorBoundary warning={inCall ? CALL_RELOAD_WARNING : undefined}>
      {/* A slow page chunk must not reach the app's Suspense, which would hide the call's layer. */}
      <Suspense fallback={<AppLoadingFallback />}>
        <Outlet />
      </Suspense>
    </RouteErrorBoundary>
  );
};

/** Has to sit inside LayoutProviders: it needs their socket. */
const DesktopSignInNotice: React.FC = () => {
  useDesktopSignInNotice();
  // Whether the socket has connected this session: the new shell tells "connecting" from "reconnecting".
  useRecordConnectionHistory();
  return null;
};

/**
 * The signed-in app around every page: the app-wide hooks (each runs exactly
 * once), the providers, the call's audio and behaviour, and then the shell, or
 * the bare page for the few routes that have no shell screen (the debug pages).
 *
 * Everything above that stays mounted, so a call never notices a change of width
 * or of route. The shell's error boundary and its Suspense sit below the voice
 * layer: a crash or a slow chunk there never unmounts the call.
 */
const AppShell: React.FC = () => {
  const { data: publicSettings } = useQuery(instanceControllerGetPublicSettingsOptions());
  const instanceName = publicSettings?.name || 'Semaphore Chat';
  const { state: voiceState, actions: voiceActions } = useVoiceConnection();

  // Sync theme settings with server (server wins on initial load)
  useThemeSync();

  // Attempt to recover voice connection after page refresh. Called here only:
  // each call holds its own "attempted" flag, so a call inside a layout would
  // try again every time that layout mounted (a breakpoint change).
  useVoiceRecovery();

  // Recover calls that silently died while backgrounded/locked (#350).
  //
  // Mounted here (always mounted) rather than inside VoiceBottomBarContent
  // (lazy, only mounted once `state.isConnected`) so its `room.on(Disconnected, ...)`
  // listener attaches as soon as `voiceState.room` exists — i.e. right after
  // connectToLiveKitRoom()'s `setRoom(room)` call, which happens BEFORE mic setup
  // and BEFORE `isConnected` flips true (see voiceActions.ts). That gap can be a
  // few seconds (mic-enable has a 5s timeout in VAD mode); a disconnect during it
  // would previously go undetected until the *next* foreground transition.
  // `useVoiceForegroundResync` only holds `import type` livekit-client references
  // (see hooks/useVoiceForegroundResync.ts and features/voice/livekitEvents.ts),
  // so mounting it here doesn't reintroduce an eager livekit-client value import.
  useVoiceForegroundResync({
    room: voiceState.room,
    getRoom: voiceActions.getRoom,
    state: voiceState,
    actions: {
      joinVoiceChannel: voiceActions.joinVoiceChannel,
      joinDmVoice: voiceActions.joinDmVoice,
      endVoiceSession: voiceActions.endVoiceSession,
    },
  });

  // Document title (with "(N)" unread prefix) + PWA icon badge
  useAppBadge(instanceName);

  // Re-sync a rotated push subscription to the backend on startup (the SW
  // can't authenticate; this is the reliable path).
  usePushResync();

  // The connected channel call's channel is noted before its route first renders, so "Open call view" lands on the
  // stage rather than the chat's loading rows (a first-render hint; the channel list answers on its own).
  const callChannelId =
    voiceState.contextType === VoiceSessionType.Channel ? (voiceState.currentChannelId ?? null) : null;
  useEffect(() => {
    if (callChannelId) noteVoiceChannels([callChannelId]);
  }, [callChannelId]);

  // Which conversation the route shows: for alerts, unread counts and marking notifications read.
  useTrackViewedConversation();

  // The shell's screen for this route, or null for a page without the shell.
  const choice = useShellChoice();

  return (
    <LayoutProviders>
      <DesktopSignInNotice />
      {/* The call's audio, subscriptions and behaviour, above the shell and
          shell: what is below swaps with the route, never these. */}
      <VoiceSessionLayer>
        {choice === null ? <BarePage /> : <LoungeShell choice={choice} />}
      </VoiceSessionLayer>
    </LayoutProviders>
  );
};

export default AppShell;
