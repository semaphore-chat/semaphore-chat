import React from "react";
import { useVoiceConnection } from "../../hooks/useVoiceConnection";
import { useLocalMediaState } from "../../hooks/useLocalMediaState";
import { useDeafenEffect } from "../../hooks/useDeafenEffect";
import { usePushToTalk } from "../../hooks/usePushToTalk";
import { useVoicePublishPermissions } from "../../hooks/useVoicePublishPermissions";
import { useWakeLock } from "../../hooks/useWakeLock";
import { useMicForegroundRecovery } from "../../hooks/useMicForegroundRecovery";
import { useVoiceSettings } from "../../hooks/useVoiceSettings";
import { useVoicePresenceHeartbeat } from "../../hooks/useVoicePresenceHeartbeat";
import { useBackgroundVoiceKeepAlive } from "../../hooks/useBackgroundVoiceKeepAlive";
import { useVoiceMediaSession } from "../../hooks/useVoiceMediaSession";
import { useServerMuteEffect } from "../../hooks/useServerMuteEffect";
import { useRemoteVolumeEffect } from "../../hooks/useRemoteVolumeEffect";
import { useScreenShareSession } from "../../hooks/useScreenShareSession";
import { useSoundboardEvents } from "../../hooks/useSoundboardEvents";
import { useChannelBitrate } from "../../hooks/useChannelBitrate";

/**
 * What a call does while it is active (connected, in a channel or DM),
 * whatever is on screen. Renders nothing.
 */
const ActiveCallEffects: React.FC = () => {
  const { state, actions } = useVoiceConnection();
  const { isMicrophoneEnabled } = useLocalMediaState();
  const publish = useVoicePublishPermissions();

  // The one push-to-talk engine (key listeners, mode switches); the UI reads
  // it through usePushToTalkStatus().
  usePushToTalk({ canSpeak: publish.canSpeak });

  // Prevent tab freeze / OS suspension while in voice
  useBackgroundVoiceKeepAlive({ isConnected: state.isConnected });

  // Keep the screen awake while connected (touch devices); no-op
  // where the Wake Lock API is unsupported.
  useWakeLock(state.isConnected);

  // A microphone the system ended or muted in the background comes back
  const { isPushToTalk } = useVoiceSettings();
  useMicForegroundRecovery(state.room, {
    isDeafened: state.isDeafened,
    isServerMuted: state.isServerMuted,
    isPushToTalk,
  });

  // Surface the call via the Media Session API (Android ongoing-call
  // notification + higher background process priority, see #350)
  useVoiceMediaSession({
    isConnected: state.isConnected,
    contextName: state.channelName ?? state.dmGroupName,
    isMicrophoneEnabled,
    onHangup: actions.leaveVoiceChannel,
    onToggleMic: actions.toggleMute,
  });

  // A change to the channel's bitrate reaches the running call
  useChannelBitrate(state.currentChannelId, state.room);

  // Keep voice presence TTL alive in Redis while connected
  useVoicePresenceHeartbeat({
    channelId: state.currentChannelId,
    dmGroupId: state.currentDmGroupId,
    contextType: state.contextType,
    room: state.room,
  });

  // Listen for server mute WS events and enforce on local user
  useServerMuteEffect();

  // A screen share's audio-failed notice
  useScreenShareSession();

  // Soundboard sounds that each client plays itself (#1309)
  useSoundboardEvents();

  return null;
};

/**
 * The call's behaviour, whatever is on screen. Renders nothing.
 *
  * These hooks do not belong to any bar or screen: they must not stop when
  * one unmounts. `VoiceSessionLayer` mounts this once, above the shell:
 *
 * - from the moment a Room exists (`setRoom()` runs before the mic is set up
 *   and before `isConnected`): what the user hears, i.e. deafen and per-user
 *   volume, so a user who joins deafened never hears the first seconds;
 * - with `active` (connected, in a channel or DM: the condition the bar's
 *   content mounts on): everything else.
 *
 * Loaded lazily (default export): several of these hooks import runtime
 * values from livekit-client, which must stay out of the eager bundle (PR-11,
 * scripts/check-bundle-budget.mjs).
 */
const VoiceSessionEffects: React.FC<{ active: boolean }> = ({ active }) => {
  // Implement proper deafen functionality (mute received audio)
  useDeafenEffect();

  // Reapply per-user volume from localStorage when remote tracks change
  useRemoteVolumeEffect();

  return active ? <ActiveCallEffects /> : null;
};

export default VoiceSessionEffects;
