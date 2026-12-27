import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

// Mock all external dependencies before imports
const mockLocalParticipant = {
  setMicrophoneEnabled: vi.fn().mockResolvedValue(undefined),
  setCameraEnabled: vi.fn().mockResolvedValue(undefined),
  setScreenShareEnabled: vi.fn().mockResolvedValue(undefined),
  setMetadata: vi.fn().mockResolvedValue(undefined),
  isMicrophoneEnabled: true,
  isCameraEnabled: false,
  isScreenShareEnabled: false,
  metadata: JSON.stringify({ isDeafened: false }),
  identity: 'user-1',
  getTrackPublication: vi.fn().mockReturnValue(null),
  trackPublications: new Map<string, unknown>(),
  unpublishTrack: vi.fn().mockResolvedValue(undefined),
};

const mockRoomInstance = {
  connect: vi.fn().mockResolvedValue(undefined),
  disconnect: vi.fn().mockResolvedValue(undefined),
  state: 'connected',
  localParticipant: mockLocalParticipant,
  switchActiveDevice: vi.fn().mockResolvedValue(undefined),
  getActiveDevice: vi.fn().mockReturnValue(undefined),
};

// Captures handlers registered via room.on() so tests can fire room events
const roomCtorArgs: unknown[] = [];
const roomEventHandlers: Record<string, (...args: unknown[]) => unknown> = {};

vi.mock('livekit-client', () => {
  class MockRoom {
    constructor(options?: unknown) {
      roomCtorArgs.push(options);
    }
    connect = mockRoomInstance.connect;
    disconnect = mockRoomInstance.disconnect;
    state = mockRoomInstance.state;
    localParticipant = mockRoomInstance.localParticipant;
    switchActiveDevice = mockRoomInstance.switchActiveDevice;
    getActiveDevice = mockRoomInstance.getActiveDevice;
    engine = (mockRoomInstance as { engine?: unknown }).engine;
    get connectionState() { return this.state; }
    on = vi.fn((event: string, handler: (...args: unknown[]) => unknown) => {
      roomEventHandlers[event] = handler;
      return this;
    });
  }
  return {
    Room: MockRoom,
    RoomEvent: {
      Reconnecting: 'reconnecting',
      Reconnected: 'reconnected',
      SignalConnected: 'signalConnected',
      Disconnected: 'disconnected',
      MediaDevicesChanged: 'mediaDevicesChanged',
      ActiveDeviceChanged: 'activeDeviceChanged',
      TrackMuted: 'trackMuted',
      TrackUnmuted: 'trackUnmuted',
      LocalTrackPublished: 'localTrackPublished',
      LocalTrackUnpublished: 'localTrackUnpublished',
    },
    DisconnectReason: {},
    VideoCaptureOptions: {},
    AudioCaptureOptions: {},
    // Referenced by utils/livekitWorkerTimers.ts (imported via voiceActions)
    CriticalTimers: {
      setTimeout: vi.fn(),
      setInterval: vi.fn(),
      clearTimeout: vi.fn(),
      clearInterval: vi.fn(),
    },
  };
});

vi.mock('../../api-client/sdk.gen', () => ({
  channelsControllerFindOne: vi.fn(async () => ({ data: { voiceBitrateKbps: null } })),
  livekitControllerGenerateToken: vi.fn().mockResolvedValue({ data: { token: 'mock-token' } }),
  livekitControllerGenerateDmToken: vi.fn().mockResolvedValue({ data: { token: 'mock-dm-token' } }),
  voicePresenceControllerJoinPresence: vi.fn().mockResolvedValue(undefined),
  voicePresenceControllerLeavePresence: vi.fn().mockResolvedValue(undefined),
  voicePresenceControllerUpdateDeafenState: vi.fn().mockResolvedValue(undefined),
  dmVoicePresenceControllerUpdateDmDeafenState: vi.fn().mockResolvedValue(undefined),
  voiceDiagnosticsControllerReportJoinFailure: vi.fn().mockResolvedValue(undefined),
  soundboardControllerPlaySound: vi.fn(),
  soundboardControllerStopSound: vi.fn().mockResolvedValue(undefined),
  voicePresenceControllerRefreshPresence: vi.fn().mockResolvedValue(undefined),
}));

const soundboard = vi.hoisted(() => ({
  played: vi.fn(),
  stopAll: vi.fn(),
  setCooldown: vi.fn(),
  stopped: vi.fn(),
  stopUser: vi.fn(),
  joining: vi.fn(),
  getSnapshot: vi.fn(),
  dispose: vi.fn(),
  trackPlay: vi.fn(),
  trackStop: vi.fn(),
  trackDispose: vi.fn(),
  fetch: vi.fn(),
}));
vi.mock('../../features/voice/soundEventPlayer', () => ({
  soundEvents: soundboard,
  soundEventPlayer: { dispose: soundboard.dispose },
}));
vi.mock('../../features/voice/soundboardPlayer', () => ({
  SOUNDBOARD_TRACK_NAME: 'soundboard',
  soundboardPlayer: { play: soundboard.trackPlay, stop: soundboard.trackStop, dispose: soundboard.trackDispose },
}));
vi.mock('../../utils/authenticatedFetch', () => ({ fetchWithSession: soundboard.fetch }));
vi.mock('../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../utils/tokenService')>()),
  getAccessToken: () => 'token',
}));

vi.mock('../../main', () => ({
  queryClient: { invalidateQueries: vi.fn() },
}));

vi.mock('../../utils/storage', () => ({
  getCachedItem: vi.fn().mockReturnValue(null),
  setCachedItem: vi.fn(),
  removeCachedItem: vi.fn(),
}));

vi.mock('../../utils/screenShareState', () => ({
  DEFAULT_SCREEN_SHARE_SETTINGS: { resolution: '1080p', fps: 30, enableAudio: true },
}));

vi.mock('../../utils/screenShareResolution', () => ({
  getResolutionConfig: vi.fn().mockReturnValue({ width: 1920, height: 1080, frameRate: 30 }),
  getScreenShareAudioConfig: vi.fn().mockReturnValue(true),
}));

vi.mock('../../features/voice/screenSharePublish', () => ({
  publishScreenShare: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('../../hooks/useSound', () => ({
  playSound: vi.fn(),
  Sounds: {
    connected: 'connected',
    disconnected: 'disconnected',
    toggleOn: 'toggleOn',
    toggleOff: 'toggleOff',
    screenShareStarted: 'screenShareStarted',
    screenShareStopped: 'screenShareStopped',
    error: 'error',
  },
}));

vi.mock('../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import {
  joinVoiceChannel,
  joinDmVoice,
  leaveVoiceChannel,
  endVoiceSession,
  discardRoomForRejoin,
  getPendingJoin,
  beginJoin,
  endJoin,
  cancelPendingJoin,
  LEAVE_REST_TIMEOUT_MS,
  MIC_ENABLE_TIMEOUT_MS,
  toggleMicrophone,
  toggleDeafenUnified,
  toggleCameraUnified,
  switchAudioInputDevice,
  switchAudioOutputDevice,
  toggleScreenShareUnified,
  getRoomOptions,
  canPublishMicrophone,
  TOKEN_REQUEST_TIMEOUT_MS,
  MIC_RESTORE_WAIT_MS,
  cancelMicWait,
  playSoundboard,
  stopSoundboard,
} from '../../features/voice/voiceActions';
import { voicePresenceControllerRefreshPresence, soundboardControllerPlaySound, soundboardControllerStopSound } from '../../api-client/sdk.gen';
import { definitiveRejoinFailure } from '../../features/voice/voiceEndReason';
import { FORCED_RELAY_MEMORY_MS } from '../../features/voice/joinAttemptLog';
import { isCallMicMuted, isMicTurnedOff, setCallMicMuted, setMicTurnedOff } from '../../features/voice/callMic';
import { channelsControllerFindOne, livekitControllerGenerateDmToken } from '../../api-client/sdk.gen';
import { VoiceActionType, VoiceEndReason, VoiceFailureKind, VoiceSessionType, type VoiceState } from '../../contexts/VoiceContext';
import { playSound } from '../../hooks/useSound';
import { setVoiceReconnectCanceller } from '../../features/voice/reconnectControl';
import type { Room } from 'livekit-client';
import { livekitControllerGenerateToken, voicePresenceControllerJoinPresence, voicePresenceControllerLeavePresence, voicePresenceControllerUpdateDeafenState, dmVoicePresenceControllerUpdateDmDeafenState } from '../../api-client/sdk.gen';
import { getCachedItem, setCachedItem } from '../../utils/storage';
import { isUpdateDeferred, setUpdateDeferred } from '../../utils/swUpdate';
import { JOIN_PRESENCE_TIMEOUT_MS, ICE_SUMMARY_DELAY_MS } from '../../features/voice/voiceActions';
import { getJoinAttempts, resetJoinAttempts } from '../../features/voice/joinAttemptLog';
import { resetJoinFailureReporting } from '../../features/voice/joinFailureReport';
import { voiceDiagnosticsControllerReportJoinFailure } from '../../api-client/sdk.gen';
import { publishScreenShare } from '../../features/voice/screenSharePublish';
import { DEFAULT_SCREEN_SHARE_SETTINGS } from '../../utils/screenShareState';
import { getScreenShareAudioConfig } from '../../utils/screenShareResolution';
import { getMicPublishDefaults } from '../../utils/voiceQuality';
import { queryClient } from '../../queryClient';

function createMockDeps(overrides: Partial<{
  channelId: string | null;
  dmGroupId: string | null;
  isDeafened: boolean;
  isServerMuted: boolean;
  wasMutedBeforeDeafen: boolean;
  selectedAudioInputId: string | null;
  room: unknown;
}> = {}) {
  const dispatch = vi.fn();
  const showNotification = vi.fn();
  const hasRoomOverride = 'room' in overrides;
  // Like RoomProvider: setRoom changes what getRoom returns (synchronously)
  let room = hasRoomOverride ? overrides.room : mockRoomInstance;
  return {
    dispatch,
    showNotification,
    getVoiceState: (): VoiceState => ({
      isConnected: true,
      isConnecting: false,
      connectionError: null,
      contextType: VoiceSessionType.Channel,
      currentChannelId: 'channelId' in overrides ? (overrides.channelId ?? null) : 'ch-1',
      connectingChannelId: null,
      connectingDmGroupId: null,
      channelName: 'General',
      communityId: 'c1',
      isPrivate: false,
      createdAt: '2025-01-01',
      currentDmGroupId: 'dmGroupId' in overrides ? (overrides.dmGroupId ?? null) : null,
      dmGroupName: null,
      isDeafened: overrides.isDeafened ?? false,
      isServerMuted: overrides.isServerMuted ?? false,
      screenShareAudioFailed: false,
      selectedAudioInputId: 'selectedAudioInputId' in overrides ? (overrides.selectedAudioInputId ?? null) : null,
      selectedAudioOutputId: null,
      selectedVideoInputId: null,
      wasMutedBeforeDeafen: overrides.wasMutedBeforeDeafen ?? false,
      watchingCameras: new Set<string>(),
      watchingScreenShares: new Set<string>(),
      hiddenLocalTiles: new Set<string>(),
      reconnect: null,
      lastEnded: null,
      joinFailure: null,
    }),
    getRoom: () => room as Room | null,
    setRoom: vi.fn((next: Room | null) => { room = next; }),
  };
}

describe('voiceActions', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockRoomInstance.localParticipant.isMicrophoneEnabled = true;
    mockRoomInstance.localParticipant.metadata = JSON.stringify({ isDeafened: false });
    mockRoomInstance.getActiveDevice.mockReturnValue(undefined);
    Object.keys(roomEventHandlers).forEach((key) => delete roomEventHandlers[key]);
    roomCtorArgs.length = 0;
    vi.mocked(getCachedItem).mockReturnValue(null);
    vi.mocked(publishScreenShare).mockResolvedValue(undefined);
    mockLocalParticipant.isScreenShareEnabled = false;
  });

  describe('entrance sounds held during a join', () => {
    const params = {
      channelId: 'ch-1', channelName: 'General', communityId: 'c-1', isPrivate: false, createdAt: '2024-01-01',
      user: { id: 'user-1', username: 'test' }, connectionInfo: { url: 'wss://lk' },
    };

    it('tells the player which channel is being joined, before the token is asked for', async () => {
      vi.mocked(livekitControllerGenerateToken).mockImplementationOnce((() => {
        expect(soundboard.joining).toHaveBeenLastCalledWith('ch-1');
        return Promise.resolve({ data: { token: 't' } });
      }) as never);
      await joinVoiceChannel(params, createMockDeps());
      expect(soundboard.joining).toHaveBeenCalledTimes(1);
    });

    it('drops them when the join fails', async () => {
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce(new Error('Token failed'));
      await expect(joinVoiceChannel(params, createMockDeps())).rejects.toThrow('Token failed');
      expect(soundboard.joining).toHaveBeenLastCalledWith(null);
    });

    it('drops them on a hang-up, but not when a new join leaves the old call', async () => {
      const state = { channelId: 'ch-0' };
      await leaveVoiceChannel(createMockDeps(state), { keepPendingJoin: true });
      expect(soundboard.joining).not.toHaveBeenCalled();
      await leaveVoiceChannel(createMockDeps(state));
      expect(soundboard.joining).toHaveBeenLastCalledWith(null);
    });
  });

  describe('joinVoiceChannel', () => {
    const params = {
      channelId: 'ch-1',
      channelName: 'General',
      communityId: 'c1',
      isPrivate: false,
      createdAt: '2025-01-01',
      user: { id: 'user-1', username: 'testuser', displayName: 'Test User' },
      connectionInfo: { url: 'ws://localhost:7880' },
    };

    it('dispatches SET_CONNECTING then SET_CONNECTED on success', async () => {
      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);

      expect(deps.dispatch).toHaveBeenCalledWith({
        type: VoiceActionType.SetConnecting,
        payload: true,
        channelId: 'ch-1',
      });
      expect(deps.dispatch).toHaveBeenCalledWith({
        type: VoiceActionType.SetConnected,
        payload: { channelId: 'ch-1', channelName: 'General', communityId: 'c1', isPrivate: false, createdAt: '2025-01-01' },
      });
    });

    it("builds the room with the channel's bitrate", async () => {
      vi.mocked(channelsControllerFindOne).mockResolvedValueOnce({ data: { id: 'ch-1', voiceBitrateKbps: 64 } } as never);
      await joinVoiceChannel(params, createMockDeps());

      expect(roomCtorArgs[0]).toMatchObject({ publishDefaults: getMicPublishDefaults('high', 64) });
    });

    it('joins without the channel bitrate shortly after the token when the channel never answers', async () => {
      vi.useFakeTimers();
      try {
        vi.mocked(channelsControllerFindOne).mockReturnValueOnce(new Promise(() => {}) as never);
        const deps = createMockDeps();
        const joined = joinVoiceChannel({ ...params, channelId: 'ch-silent' }, deps);

        await vi.advanceTimersByTimeAsync(200);
        expect(roomCtorArgs).toHaveLength(0);
        await vi.advanceTimersByTimeAsync(100);
        expect(roomCtorArgs[0]).toMatchObject({ publishDefaults: getMicPublishDefaults('high') });
        await joined;
        expect(deps.dispatch).toHaveBeenCalledWith(expect.objectContaining({ type: VoiceActionType.SetConnected }));
      } finally {
        vi.useRealTimers();
      }
    }, 10_000);

    it('joins at the usual quality when the channel cannot be read', async () => {
      vi.mocked(channelsControllerFindOne).mockRejectedValueOnce(new Error('offline'));
      await joinVoiceChannel(params, createMockDeps());

      expect(roomCtorArgs[0]).toMatchObject({ publishDefaults: getMicPublishDefaults('high') });
    });

    it('enables the microphone on a normal join', async () => {
      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(true, expect.anything());
    });

    it('startMuted ("Join muted" / listen-only) keeps the microphone off', async () => {
      const deps = createMockDeps();
      await joinVoiceChannel({ ...params, startMuted: true }, deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).not.toHaveBeenCalledWith(true, expect.anything());
      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(false);
      expect(deps.dispatch).toHaveBeenCalledWith(expect.objectContaining({ type: VoiceActionType.SetConnected }));
    });

    describe('mic permission from the token (listen-only joins from anywhere)', () => {
      const withPermissions = (permissions: unknown) => {
        (mockLocalParticipant as Record<string, unknown>).permissions = permissions;
      };
      beforeEach(() => withPermissions(undefined));

      it('skips enabling the mic when the token cannot publish at all', async () => {
        withPermissions({ canPublish: false, canPublishSources: [] });
        await joinVoiceChannel(params, createMockDeps());
        expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).not.toHaveBeenCalledWith(true, expect.anything());
        withPermissions(undefined);
      });

      it('skips enabling the mic when the allowed sources lack MICROPHONE', async () => {
        withPermissions({ canPublish: true, canPublishSources: [1, 3, 4] });
        await joinVoiceChannel(params, createMockDeps());
        expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).not.toHaveBeenCalledWith(true, expect.anything());
        withPermissions(undefined);
      });

      it('enables the mic when MICROPHONE is allowed', async () => {
        withPermissions({ canPublish: true, canPublishSources: [2] });
        await joinVoiceChannel(params, createMockDeps());
        expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(true, expect.anything());
        withPermissions(undefined);
      });
    });

    describe('saved mic state for a recovery rejoin', () => {
      const savedCall = () =>
        vi.mocked(setCachedItem).mock.calls.filter(([key]) => key === 'semaphore_voice_connection').slice(-1)[0]?.[1] as
          | { micMuted?: boolean }
          | undefined;

      it("saves the signed-in user's id with the connection, so only they rejoin", async () => {
        const body = btoa(JSON.stringify({ sub: 'user-a' }));
        const tokens = await import('../../utils/tokenService');
        tokens.setAccessToken(`h.${body}.s`);
        try {
          await joinVoiceChannel(params, createMockDeps());
          expect(savedCall()).toMatchObject({ channelId: 'ch-1', userId: 'user-a' });
        } finally {
          tokens.clearTokens();
        }
      });

      it('saves micMuted with the connection', async () => {
        await joinVoiceChannel(params, createMockDeps());
        expect(savedCall()).toMatchObject({ channelId: 'ch-1', micMuted: false });
      });

      it('a DM join that starts muted saves micMuted', async () => {
        mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
        await joinDmVoice(
          { dmGroupId: 'dm-1', dmGroupName: 'DM', user: params.user, connectionInfo: params.connectionInfo, startMuted: true },
          createMockDeps(),
        );
        expect(savedCall()).toMatchObject({ dmGroupId: 'dm-1', micMuted: true });
      });

      it('a DM join with the mic on saves micMuted false', async () => {
        await joinDmVoice(
          { dmGroupId: 'dm-1', dmGroupName: 'DM', user: params.user, connectionInfo: params.connectionInfo },
          createMockDeps(),
        );
        expect(savedCall()).toMatchObject({ dmGroupId: 'dm-1', micMuted: false });
      });

      it('updates the saved micMuted when the local mic is muted later', async () => {
        await joinVoiceChannel(params, createMockDeps());
        vi.mocked(getCachedItem).mockImplementation((key: string) =>
          key === 'semaphore_voice_connection' ? { contextType: 'channel', channelId: 'ch-1', micMuted: false, timestamp: 1 } : null,
        );
        mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
        roomEventHandlers['trackMuted']();
        expect(savedCall()).toMatchObject({ micMuted: true, timestamp: 1 });
      });

      it('does not save a teardown unpublish as muted: a reload rejoins with the mic as the user left it', async () => {
        await joinVoiceChannel(params, createMockDeps());
        vi.mocked(getCachedItem).mockImplementation((key: string) =>
          key === 'semaphore_voice_connection' ? { contextType: 'channel', channelId: 'ch-1', micMuted: false, timestamp: 1 } : null,
        );
        // A page unload (or a leave, or a device switch) unpublishes the mic track without the user muting it; the
        // recovery must not read that as "the user was muted".
        mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
        roomEventHandlers['localTrackUnpublished']?.();
        expect(savedCall()?.micMuted).toBe(false);
      });
    });

    it('a DM token request says this app shows the replay notice, a rejoin too', async () => {
      await joinDmVoice(
        { dmGroupId: 'dm-1', dmGroupName: 'Alice', user: params.user, connectionInfo: params.connectionInfo, quiet: true },
        createMockDeps(),
      );
      expect(livekitControllerGenerateDmToken).toHaveBeenCalledWith(
        expect.objectContaining({ body: expect.objectContaining({ roomId: 'dm-1', replayNotice: true }) }),
      );
    });

    it('requests a token and connects to the room', async () => {
      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);

      expect(livekitControllerGenerateToken).toHaveBeenCalledWith({
        body: { roomId: 'ch-1', identity: 'user-1', name: 'Test User', soundEvents: true, replayNotice: true },
        throwOnError: true,
        signal: expect.any(AbortSignal),
      });
      // autoSubscribe: false must be passed to connect() (RoomConnectOptions),
      // NOT the Room constructor — passing it to the constructor was a silent
      // no-op for the product's entire life (#365).
      expect(mockRoomInstance.connect).toHaveBeenCalledWith('ws://localhost:7880', 'mock-token', {
        autoSubscribe: false,
      });
    });

    it('calls voicePresenceControllerJoinPresence', async () => {
      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);

      expect(voicePresenceControllerJoinPresence).toHaveBeenCalledWith({
        path: { channelId: 'ch-1' },
        signal: expect.any(AbortSignal),
      });
    });

    it('dispatches SET_CONNECTION_ERROR on token failure', async () => {
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce(new Error('Token failed'));
      const deps = createMockDeps();

      await expect(joinVoiceChannel(params, deps)).rejects.toThrow('Token failed');
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetConnectionError, payload: 'Token failed' });
    });

    it('calls setRoom(null) on failure', async () => {
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce(new Error('fail'));
      const deps = createMockDeps();

      await expect(joinVoiceChannel(params, deps)).rejects.toThrow();
      expect(deps.setRoom).toHaveBeenCalledWith(null);
    });

    it('applies "default" device preference on connect', async () => {
      vi.mocked(getCachedItem).mockReturnValue({
        audioInputDeviceId: 'default',
        audioOutputDeviceId: 'default',
        videoInputDeviceId: 'default',
      });
      // Mock navigator.mediaDevices.enumerateDevices
      Object.defineProperty(navigator, 'mediaDevices', {
        value: {
          enumerateDevices: vi.fn().mockResolvedValue([
            { deviceId: 'default', kind: 'audioinput', label: 'Default', groupId: '1' },
            { deviceId: 'default', kind: 'audiooutput', label: 'Default', groupId: '1' },
          ]),
        },
        configurable: true,
      });

      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);

      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audioinput', 'default');
      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audiooutput', 'default');
    });

    it('applies explicit device preference on connect', async () => {
      vi.mocked(getCachedItem).mockReturnValue({
        audioInputDeviceId: 'mic-123',
        audioOutputDeviceId: 'speaker-456',
        videoInputDeviceId: 'default',
      });
      Object.defineProperty(navigator, 'mediaDevices', {
        value: {
          enumerateDevices: vi.fn().mockResolvedValue([
            { deviceId: 'mic-123', kind: 'audioinput', label: 'USB Mic', groupId: '1' },
            { deviceId: 'speaker-456', kind: 'audiooutput', label: 'USB Speaker', groupId: '2' },
          ]),
        },
        configurable: true,
      });

      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);

      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audioinput', 'mic-123');
      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audiooutput', 'speaker-456');
    });
  });

  describe('leaveVoiceChannel', () => {
    it('disconnects room and dispatches SET_DISCONNECTED', async () => {
      const deps = createMockDeps();
      await leaveVoiceChannel(deps);

      expect(mockRoomInstance.disconnect).toHaveBeenCalled();
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetDisconnected });
    });

    it('calls voicePresenceControllerLeavePresence', async () => {
      const deps = createMockDeps();
      await leaveVoiceChannel(deps);

      expect(voicePresenceControllerLeavePresence).toHaveBeenCalledWith({
        path: { channelId: 'ch-1' },
        signal: expect.any(AbortSignal),
      });
    });

    it('returns early when no channel or room', async () => {
      const deps = createMockDeps({ channelId: null, room: null });
      await leaveVoiceChannel(deps);

      expect(deps.dispatch).not.toHaveBeenCalled();
    });
  });

  describe('toggleMicrophone', () => {
    it('disables mic when currently enabled (no audio options)', async () => {
      mockRoomInstance.localParticipant.isMicrophoneEnabled = true;
      const deps = createMockDeps();
      await toggleMicrophone(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(false, undefined);
    });

    it('enables mic when currently disabled with audio capture options', async () => {
      mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
      const deps = createMockDeps();
      await toggleMicrophone(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(
        true,
        expect.objectContaining({
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
          voiceIsolation: false,
        }),
      );
    });

    it('returns early when no room', async () => {
      const deps = createMockDeps({ room: null });
      await toggleMicrophone(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).not.toHaveBeenCalled();
    });

    it('blocks unmute when server-muted', async () => {
      mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
      const deps = createMockDeps({ isServerMuted: true });
      await toggleMicrophone(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).not.toHaveBeenCalled();
    });

    it('allows mute (self-mute) when server-muted and mic is on', async () => {
      // User is server-muted but mic is still enabled — they should be able to self-mute
      mockRoomInstance.localParticipant.isMicrophoneEnabled = true;
      const deps = createMockDeps({ isServerMuted: true });
      await toggleMicrophone(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(false, undefined);
    });
  });

  describe('toggleDeafenUnified', () => {
    it('dispatches SET_DEAFENED and leaves the metadata to the server', async () => {
      const deps = createMockDeps({ isDeafened: false });
      await toggleDeafenUnified(deps);

      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetDeafened, payload: true });
      // The token can't update its own metadata: the deafen endpoint sets it
      expect(mockRoomInstance.localParticipant.setMetadata).not.toHaveBeenCalled();
    });

    it('mutes mic when deafening if mic was enabled', async () => {
      mockRoomInstance.localParticipant.isMicrophoneEnabled = true;
      const deps = createMockDeps({ isDeafened: false });
      await toggleDeafenUnified(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(false);
    });

    it('calls voicePresenceControllerUpdateDeafenState when in a channel', async () => {
      const deps = createMockDeps({ isDeafened: false });
      await toggleDeafenUnified(deps);

      expect(voicePresenceControllerUpdateDeafenState).toHaveBeenCalledWith({
        path: { channelId: 'ch-1' },
        body: { isDeafened: true },
      });
    });

    it('calls the DM deafen API in a DM call', async () => {
      const deps = createMockDeps({ isDeafened: false, channelId: null, dmGroupId: 'dm-1' });
      await toggleDeafenUnified(deps);

      expect(voicePresenceControllerUpdateDeafenState).not.toHaveBeenCalled();
      expect(dmVoicePresenceControllerUpdateDmDeafenState).toHaveBeenCalledWith({
        path: { dmGroupId: 'dm-1' },
        body: { isDeafened: true },
      });
    });

    it('still deafens when the deafen API fails', async () => {
      vi.mocked(voicePresenceControllerUpdateDeafenState).mockRejectedValueOnce(new Error('offline'));
      mockRoomInstance.localParticipant.isMicrophoneEnabled = true;
      const deps = createMockDeps({ isDeafened: false });

      await expect(toggleDeafenUnified(deps)).resolves.toBeUndefined();
      expect(deps.dispatch).not.toHaveBeenCalledWith({ type: VoiceActionType.SetDeafened, payload: false });
      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(false);
    });

    it('rolls back deafen state on error', async () => {
      mockRoomInstance.localParticipant.isMicrophoneEnabled = true;
      mockRoomInstance.localParticipant.setMicrophoneEnabled.mockRejectedValueOnce(new Error('fail'));
      const deps = createMockDeps({ isDeafened: false });

      await expect(toggleDeafenUnified(deps)).rejects.toThrow('fail');
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetDeafened, payload: false });
    });

    it('does not restore mic when undeafening if server-muted', async () => {
      mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
      const deps = createMockDeps({ isDeafened: true, isServerMuted: true, wasMutedBeforeDeafen: false });
      await toggleDeafenUnified(deps);

      // Should undeafen but NOT re-enable mic because server-muted
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetDeafened, payload: false });
      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).not.toHaveBeenCalled();
    });
  });

  describe('undeafen in push-to-talk', () => {
    it('leaves the mic muted even if it was open when deafened', async () => {
      vi.mocked(getCachedItem).mockReturnValue({ inputMode: 'push_to_talk' });
      mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
      const deps = createMockDeps({ isDeafened: true, wasMutedBeforeDeafen: false });

      await toggleDeafenUnified(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).not.toHaveBeenCalled();
    });
  });

  describe('switchAudioInputDevice', () => {
    const setDevices = (devices: Array<{ deviceId: string; kind: string; label: string }>) => {
      Object.defineProperty(navigator, 'mediaDevices', {
        value: { enumerateDevices: vi.fn().mockResolvedValue(devices) },
        configurable: true,
      });
    };

    it('calls room.switchActiveDevice and dispatches', async () => {
      setDevices([{ deviceId: 'device-123', kind: 'audioinput', label: 'Mic' }]);
      const deps = createMockDeps();
      await switchAudioInputDevice('device-123', deps);

      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audioinput', 'device-123');
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetSelectedAudioInputId, payload: 'device-123' });
    });

    it('returns early when no room', async () => {
      const deps = createMockDeps({ room: null });
      await switchAudioInputDevice('device-123', deps);

      expect(mockRoomInstance.switchActiveDevice).not.toHaveBeenCalled();
    });

    it('falls back to the previous device and says which one it switched back to', async () => {
      setDevices([
        { deviceId: 'prev-mic', kind: 'audioinput', label: 'Desk Mic' },
        { deviceId: 'gone-mic', kind: 'audioinput', label: 'Gone Mic' },
        { deviceId: 'default', kind: 'audioinput', label: 'Default Mic' },
      ]);
      mockRoomInstance.switchActiveDevice.mockRejectedValueOnce(new Error('device gone'));
      const deps = createMockDeps({ selectedAudioInputId: 'prev-mic' });

      await switchAudioInputDevice('gone-mic', deps);

      expect(mockRoomInstance.switchActiveDevice.mock.calls).toEqual([
        ['audioinput', 'gone-mic'],
        ['audioinput', 'prev-mic'],
      ]);
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetSelectedAudioInputId, payload: 'prev-mic' });
      expect(setCachedItem).toHaveBeenCalledWith(
        'semaphore_device_preferences',
        expect.objectContaining({ audioInputDeviceId: 'prev-mic' }),
      );
      expect(deps.showNotification).toHaveBeenCalledTimes(1);
      expect(deps.showNotification).toHaveBeenCalledWith(
        "That microphone isn't available. Switched back to Desk Mic.",
        'error',
      );
    });

    it('falls back to default when the previous device is gone too', async () => {
      setDevices(['default', 'prev-mic', 'gone-mic'].map((deviceId) => ({ deviceId, kind: 'audioinput', label: deviceId === 'default' ? 'Default Mic' : deviceId })));
      mockRoomInstance.switchActiveDevice
        .mockRejectedValueOnce(new Error('device gone'))
        .mockRejectedValueOnce(new Error('previous gone'));
      const deps = createMockDeps({ selectedAudioInputId: 'prev-mic' });

      await switchAudioInputDevice('gone-mic', deps);

      expect(mockRoomInstance.switchActiveDevice.mock.calls).toEqual([
        ['audioinput', 'gone-mic'],
        ['audioinput', 'prev-mic'],
        ['audioinput', 'default'],
      ]);
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetSelectedAudioInputId, payload: 'default' });
      expect(setCachedItem).toHaveBeenCalledWith(
        'semaphore_device_preferences',
        expect.objectContaining({ audioInputDeviceId: 'default' }),
      );
      expect(deps.showNotification).toHaveBeenCalledTimes(1);
      expect(deps.showNotification).toHaveBeenCalledWith(
        "That microphone isn't available. Switched back to Default Mic.",
        'error',
      );
    });

    it('says no other microphone could be started when every fallback fails', async () => {
      setDevices(['default', 'prev-mic', 'gone-mic'].map((deviceId) => ({ deviceId, kind: 'audioinput', label: deviceId === 'default' ? 'Default Mic' : deviceId })));
      mockRoomInstance.switchActiveDevice
        .mockRejectedValueOnce(new Error('device gone'))
        .mockRejectedValueOnce(new Error('previous gone'))
        .mockRejectedValueOnce(new Error('default gone'));
      const deps = createMockDeps({ selectedAudioInputId: 'prev-mic' });

      await expect(switchAudioInputDevice('gone-mic', deps)).resolves.toBeUndefined();

      expect(mockRoomInstance.switchActiveDevice.mock.calls).toEqual([
        ['audioinput', 'gone-mic'],
        ['audioinput', 'prev-mic'],
        ['audioinput', 'default'],
      ]);
      expect(deps.dispatch).not.toHaveBeenCalled();
      expect(setCachedItem).not.toHaveBeenCalled();
      expect(deps.showNotification).toHaveBeenCalledTimes(1);
      expect(deps.showNotification).toHaveBeenCalledWith(
        "That microphone isn't available, and no other one could be started.",
        'error',
      );
    });

    it('does not fall back when microphone permission was denied', async () => {
      setDevices(['default', 'prev-mic', 'gone-mic'].map((deviceId) => ({ deviceId, kind: 'audioinput', label: deviceId === 'default' ? 'Default Mic' : deviceId })));
      mockRoomInstance.switchActiveDevice.mockRejectedValueOnce(
        Object.assign(new Error('Permission denied'), { name: 'NotAllowedError' }),
      );
      const deps = createMockDeps({ selectedAudioInputId: 'prev-mic' });

      await switchAudioInputDevice('gone-mic', deps);

      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledTimes(1);
      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audioinput', 'gone-mic');
      expect(deps.dispatch).not.toHaveBeenCalled();
      expect(deps.showNotification).toHaveBeenCalledTimes(1);
      expect(deps.showNotification).toHaveBeenCalledWith(
        "Couldn't open your microphone. Check the browser's permission and try again.",
        'error',
      );
    });
  });

  describe('switchAudioInputDevice: devices that are not there, and newer picks', () => {
    const setDevices = (...ids: string[]) => {
      Object.defineProperty(navigator, 'mediaDevices', {
        value: {
          enumerateDevices: vi.fn().mockResolvedValue(
            ids.map((deviceId) => ({ deviceId, kind: 'audioinput', label: deviceId ? `Label ${deviceId}` : '' })),
          ),
        },
        configurable: true,
      });
    };
    const switches = () => mockRoomInstance.switchActiveDevice.mock.calls.map((call) => call[1]);
    const savedInput = (id: string) =>
      expect.objectContaining({ audioInputDeviceId: id });

    beforeEach(() => mockRoomInstance.switchActiveDevice.mockReset().mockResolvedValue(true));

    it('never switches to a device that is not listed (a muted mic would "succeed")', async () => {
      setDevices('default', 'prev-mic');
      mockRoomInstance.getActiveDevice.mockReturnValue('prev-mic');
      const deps = createMockDeps();

      await switchAudioInputDevice('gone-mic', deps);

      expect(switches()).toEqual(['prev-mic']);
      expect(setCachedItem).not.toHaveBeenCalledWith('semaphore_device_preferences', savedInput('gone-mic'));
      expect(deps.showNotification).toHaveBeenCalledWith(
        "That microphone isn't available. Switched back to Label prev-mic.",
        'error',
      );
    });

    it('does not treat blank ids (no permission yet) as missing', async () => {
      setDevices('');
      await switchAudioInputDevice('some-mic', createMockDeps());

      expect(switches()).toEqual(['some-mic']);
    });

    it('falls back to the first listed input where there is no "default" device', async () => {
      setDevices('first-mic', 'second-mic');
      await switchAudioInputDevice('gone-mic', createMockDeps());

      expect(switches()).toEqual(['first-mic']);
    });

    it("prefers the room's active device over an earlier call's selection", async () => {
      setDevices('default', 'room-mic', 'old-mic');
      mockRoomInstance.getActiveDevice.mockReturnValue('room-mic');
      mockRoomInstance.switchActiveDevice.mockRejectedValueOnce(new Error('busy'));
      const deps = createMockDeps({ selectedAudioInputId: 'old-mic' });

      await switchAudioInputDevice('default', deps);

      expect(switches()).toEqual(['default', 'room-mic']);
    });

    it("an older pick's failure does not override a newer pick", async () => {
      setDevices('default', 'slow-mic', 'new-mic');
      let fail!: (error: Error) => void;
      mockRoomInstance.switchActiveDevice.mockImplementationOnce(
        () => new Promise((_, reject) => { fail = reject; }),
      );
      const deps = createMockDeps();

      const older = switchAudioInputDevice('slow-mic', deps);
      await vi.waitFor(() => expect(switches()).toEqual(['slow-mic']));
      await switchAudioInputDevice('new-mic', deps);
      fail(new Error('gone'));
      await older;

      expect(switches()).toEqual(['slow-mic', 'new-mic']);
      expect(deps.showNotification).not.toHaveBeenCalled();
      expect(setCachedItem).toHaveBeenLastCalledWith('semaphore_device_preferences', savedInput('new-mic'));
    });

    it.each(['resolves', 'rejects'])('does nothing more when the call is left before the switch %s', async (outcome) => {
      setDevices('default', 'slow-mic');
      let room: unknown = mockRoomInstance;
      const deps = { ...createMockDeps(), getRoom: () => room as Room | null };
      mockRoomInstance.switchActiveDevice.mockImplementationOnce(async () => {
        room = null;
        if (outcome === 'rejects') throw new Error('disconnected');
        return true;
      });

      await switchAudioInputDevice('slow-mic', deps);

      expect(switches()).toEqual(['slow-mic']);
      expect(setCachedItem).not.toHaveBeenCalled();
      expect(deps.showNotification).not.toHaveBeenCalled();
    });
  });

  describe('switchAudioOutputDevice', () => {
    it('calls room.switchActiveDevice and dispatches', async () => {
      const deps = createMockDeps();
      await switchAudioOutputDevice('device-456', deps);

      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audiooutput', 'device-456');
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetSelectedAudioOutputId, payload: 'device-456' });
    });

    it('returns early when no room or channel', async () => {
      const deps = createMockDeps({ channelId: null, dmGroupId: null });
      await switchAudioOutputDevice('device-456', deps);

      expect(mockRoomInstance.switchActiveDevice).not.toHaveBeenCalled();
    });
  });

  describe('toggleCameraUnified', () => {
    const saveCameraPreference = (videoInputDeviceId: string) =>
      vi.mocked(getCachedItem).mockImplementation((key: string) =>
        key === 'semaphore_device_preferences'
          ? { audioInputDeviceId: 'default', audioOutputDeviceId: 'default', videoInputDeviceId }
          : null,
      );

    it('opens the camera saved outside the call when the call has chosen none', async () => {
      saveCameraPreference('cam-saved');
      mockRoomInstance.localParticipant.isCameraEnabled = false;
      await toggleCameraUnified(createMockDeps());

      expect(mockRoomInstance.localParticipant.setCameraEnabled).toHaveBeenCalledWith(
        true,
        expect.objectContaining({ deviceId: { ideal: 'cam-saved' } }),
      );
    });

    it('leaves the browser’s default when the saved camera is "default"', async () => {
      saveCameraPreference('default');
      mockRoomInstance.localParticipant.isCameraEnabled = false;
      await toggleCameraUnified(createMockDeps());

      expect(mockRoomInstance.localParticipant.setCameraEnabled).toHaveBeenCalledWith(
        true,
        expect.objectContaining({ deviceId: undefined }),
      );
    });
  });

  describe('saying why the camera or a share did not start', () => {
    const error = (name: string, message = 'x') => Object.assign(new Error(message), { name });

    it.each([
      ['NotAllowedError', "Couldn't open your camera. Check the browser's permission and try again."],
      ['NotFoundError', 'No camera found.'],
      ['NotReadableError', "Couldn't open your camera."],
    ])('camera %s', async (name, message) => {
      mockLocalParticipant.setCameraEnabled.mockRejectedValueOnce(error(name));
      const deps = createMockDeps();
      await expect(toggleCameraUnified(deps)).rejects.toThrow();
      expect(deps.showNotification).toHaveBeenCalledExactlyOnceWith(message, 'error');
    });

    it('a cancelled share picker stays silent', async () => {
      vi.mocked(publishScreenShare).mockRejectedValueOnce(error('NotAllowedError', 'Permission denied'));
      const deps = createMockDeps();
      await expect(toggleScreenShareUnified(deps)).rejects.toThrow();
      expect(deps.showNotification).not.toHaveBeenCalled();
    });

    it.each([
      [
        error('NotAllowedError', 'Permission denied by system'),
        "Couldn't share your screen. Check the browser's and the system's permission.",
      ],
      [error('InvalidStateError', 'getDisplayMedia() requires transient activation'), "Couldn't share your screen."],
    ])('a refused share says so (%s)', async (refused, message) => {
      vi.mocked(publishScreenShare).mockRejectedValueOnce(refused);
      const deps = createMockDeps();
      await expect(toggleScreenShareUnified(deps)).rejects.toThrow();
      expect(deps.showNotification).toHaveBeenCalledExactlyOnceWith(message, 'error');
    });

    it.each([
      ['camera', toggleCameraUnified],
      ['share', toggleScreenShareUnified],
    ])('a %s press while reconnecting says so', async (_what, toggle) => {
      const deps = createMockDeps({ room: { ...mockRoomInstance, state: 'reconnecting' } });
      await expect(toggle(deps)).rejects.toThrow('Room is not connected');
      expect(deps.showNotification).toHaveBeenCalledExactlyOnceWith(
        "You're reconnecting. Try again once you're back in the call.",
        'error',
      );
    });
  });

  describe('device change handling (#346)', () => {
    const params = {
      channelId: 'ch-1',
      channelName: 'General',
      communityId: 'c1',
      isPrivate: false,
      createdAt: '2025-01-01',
      user: { id: 'user-1', username: 'testuser', displayName: 'Test User' },
      connectionInfo: { url: 'ws://localhost:7880' },
    };

    const setDeviceList = (devices: { deviceId: string; kind: string; label: string; groupId: string }[]) => {
      Object.defineProperty(navigator, 'mediaDevices', {
        value: { enumerateDevices: vi.fn().mockResolvedValue(devices) },
        configurable: true,
      });
    };

    const mockDevicePrefs = (prefs: { audioInputDeviceId: string; audioOutputDeviceId: string; videoInputDeviceId: string } | null) => {
      vi.mocked(getCachedItem).mockImplementation((key: string) =>
        key === 'semaphore_device_preferences' ? prefs : null
      );
    };

    const defaultMic = { deviceId: 'default', kind: 'audioinput', label: 'Default Mic', groupId: 'g1' };
    const usbMic = { deviceId: 'mic-123', kind: 'audioinput', label: 'USB Mic', groupId: 'g2' };
    const defaultSpeaker = { deviceId: 'default', kind: 'audiooutput', label: 'Default Speaker', groupId: 'g1' };

    it('binds audio to the default pseudo-device on join when no preferences saved', async () => {
      mockDevicePrefs(null);
      setDeviceList([defaultMic, usbMic, defaultSpeaker]);

      await joinVoiceChannel(params, createMockDeps());

      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audioinput', 'default');
      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audiooutput', 'default');
    });

    it('skips default binding when the browser has no default pseudo-device', async () => {
      mockDevicePrefs(null);
      setDeviceList([
        { deviceId: 'mic-ff', kind: 'audioinput', label: 'Mic', groupId: 'g1' },
        { deviceId: 'spk-ff', kind: 'audiooutput', label: 'Speaker', groupId: 'g1' },
      ]);

      await joinVoiceChannel(params, createMockDeps());

      expect(mockRoomInstance.switchActiveDevice).not.toHaveBeenCalled();
    });

    it('dispatches selected-device updates when LiveKit reports an active device change', async () => {
      mockDevicePrefs(null);
      setDeviceList([]);
      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);

      roomEventHandlers['activeDeviceChanged']('audioinput', 'mic-new');
      roomEventHandlers['activeDeviceChanged']('audiooutput', 'spk-new');

      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetSelectedAudioInputId, payload: 'mic-new' });
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetSelectedAudioOutputId, payload: 'spk-new' });
    });

    it('falls back to the default device when the active mic is unplugged', async () => {
      mockDevicePrefs({ audioInputDeviceId: 'mic-123', audioOutputDeviceId: 'default', videoInputDeviceId: 'default' });
      setDeviceList([defaultMic, usbMic, defaultSpeaker]);
      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);
      mockRoomInstance.switchActiveDevice.mockClear();

      mockRoomInstance.getActiveDevice.mockImplementation((kind: string) =>
        kind === 'audioinput' ? 'mic-123' : 'default'
      );
      setDeviceList([defaultMic, defaultSpeaker]); // USB mic unplugged
      await roomEventHandlers['mediaDevicesChanged']();

      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledTimes(1);
      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audioinput', 'default');
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetSelectedAudioInputId, payload: 'default' });
    });

    it('switches back to the preferred mic when it is reconnected', async () => {
      mockDevicePrefs({ audioInputDeviceId: 'mic-123', audioOutputDeviceId: 'default', videoInputDeviceId: 'default' });
      setDeviceList([defaultMic, defaultSpeaker]); // preferred mic missing at join
      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);
      mockRoomInstance.switchActiveDevice.mockClear();

      mockRoomInstance.getActiveDevice.mockReturnValue('default');
      setDeviceList([defaultMic, usbMic, defaultSpeaker]); // USB mic plugged back in
      await roomEventHandlers['mediaDevicesChanged']();

      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledTimes(1);
      expect(mockRoomInstance.switchActiveDevice).toHaveBeenCalledWith('audioinput', 'mic-123');
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetSelectedAudioInputId, payload: 'mic-123' });
    });

    it('does nothing on device change when the room is disconnected', async () => {
      mockDevicePrefs(null);
      setDeviceList([]);
      const deps = createMockDeps();
      await joinVoiceChannel(params, deps);
      const room = deps.setRoom.mock.calls[0][0] as { state: string };
      room.state = 'disconnected';
      mockRoomInstance.switchActiveDevice.mockClear();

      mockRoomInstance.getActiveDevice.mockReturnValue('mic-123');
      setDeviceList([defaultMic, defaultSpeaker]);
      await roomEventHandlers['mediaDevicesChanged']();

      expect(mockRoomInstance.switchActiveDevice).not.toHaveBeenCalled();
    });
  });

  describe('audio capture options', () => {
    it('reads custom audio processing settings from localStorage', async () => {
      vi.mocked(getCachedItem).mockImplementation((key: string) => {
        if (key === 'semaphore_voice_settings') {
          return {
            inputMode: 'voice_activity',
            echoCancellation: false,
            noiseSuppression: false,
            autoGainControl: false,
            voiceIsolation: true,
          };
        }
        return null;
      });

      mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
      const deps = createMockDeps();
      await toggleMicrophone(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(
        true,
        expect.objectContaining({
          echoCancellation: false,
          noiseSuppression: false,
          autoGainControl: false,
          voiceIsolation: true,
        }),
      );
    });

    it('uses defaults when no voice settings saved', async () => {
      vi.mocked(getCachedItem).mockReturnValue(null);

      mockRoomInstance.localParticipant.isMicrophoneEnabled = false;
      const deps = createMockDeps();
      await toggleMicrophone(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(
        true,
        expect.objectContaining({
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
          voiceIsolation: false,
        }),
      );
    });

    it('passes audio options when undeafening restores mic', async () => {
      vi.mocked(getCachedItem).mockReturnValue(null);
      mockRoomInstance.localParticipant.isMicrophoneEnabled = false;

      const deps = createMockDeps({ isDeafened: true, wasMutedBeforeDeafen: false, isServerMuted: false });
      await toggleDeafenUnified(deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(
        true,
        expect.objectContaining({
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
          voiceIsolation: false,
        }),
      );
    });

    it('passes audio options when joining a voice channel in voice activity mode', async () => {
      vi.mocked(getCachedItem).mockImplementation((key: string) => {
        if (key === 'semaphore_voice_settings') {
          return { inputMode: 'voice_activity', echoCancellation: false, voiceIsolation: true };
        }
        return null;
      });

      Object.defineProperty(navigator, 'mediaDevices', {
        value: { enumerateDevices: vi.fn().mockResolvedValue([]) },
        configurable: true,
      });

      const deps = createMockDeps();
      const params = {
        channelId: 'ch-1',
        channelName: 'General',
        communityId: 'c1',
        isPrivate: false,
        createdAt: '2025-01-01',
        user: { id: 'user-1', username: 'testuser', displayName: 'Test User' },
        connectionInfo: { url: 'ws://localhost:7880' },
      };
      await joinVoiceChannel(params, deps);

      expect(mockRoomInstance.localParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(
        true,
        expect.objectContaining({
          echoCancellation: false,
          voiceIsolation: true,
        }),
      );
    });
  });
  describe('room options', () => {
    const joinParams = {
      channelId: 'ch-1',
      channelName: 'General',
      communityId: 'c1',
      isPrivate: false,
      createdAt: '2025-01-01',
      user: { id: 'user-1', username: 'testuser', displayName: 'Test User' },
      connectionInfo: { url: 'ws://localhost:7880' },
    };

    it('getRoomOptions enables adaptiveStream and dynacast with default mic quality', () => {
      expect(getRoomOptions()).toEqual({
        adaptiveStream: true,
        dynacast: true,
        publishDefaults: getMicPublishDefaults('high'),
      });
    });

    it('joining constructs the Room with default mic publish defaults', async () => {
      await joinVoiceChannel(joinParams, createMockDeps());
      expect(roomCtorArgs).toHaveLength(1);
      expect(roomCtorArgs[0]).toMatchObject({
        adaptiveStream: true,
        dynacast: true,
        publishDefaults: { audioPreset: { maxBitrate: 96000 }, dtx: true },
      });
    });

    it('joining uses the stored music mic quality', async () => {
      vi.mocked(getCachedItem).mockImplementation((key: string) =>
        key === 'semaphore_voice_settings' ? { micQuality: 'music' } : null,
      );
      await joinVoiceChannel(joinParams, createMockDeps());
      expect(roomCtorArgs[0]).toMatchObject({
        adaptiveStream: true,
        dynacast: true,
        publishDefaults: { audioPreset: { maxBitrate: 128000 }, dtx: false },
      });
      expect(getRoomOptions().publishDefaults).toEqual(getMicPublishDefaults('music'));
    });
  });

  describe('toggleScreenShareUnified', () => {
    it('awaits nothing before starting the capture', async () => {
      const toggled = toggleScreenShareUnified(createMockDeps());
      expect(publishScreenShare).toHaveBeenCalledTimes(1);
      await toggled;
    });

    it('publishes via publishScreenShare with default settings and audio config', async () => {
      vi.mocked(getScreenShareAudioConfig).mockReturnValue(true as unknown as ReturnType<typeof getScreenShareAudioConfig>);
      const deps = createMockDeps();
      await toggleScreenShareUnified(deps);

      expect(publishScreenShare).toHaveBeenCalledWith(mockRoomInstance, DEFAULT_SCREEN_SHARE_SETTINGS, true);
      expect(mockLocalParticipant.setScreenShareEnabled).not.toHaveBeenCalled();
    });

    it('retries without audio on NotReadableError and flags the failure', async () => {
      const err = Object.assign(new Error('Could not start audio source'), { name: 'NotReadableError' });
      vi.mocked(publishScreenShare).mockRejectedValueOnce(err);
      const deps = createMockDeps();
      await toggleScreenShareUnified(deps);

      expect(publishScreenShare).toHaveBeenCalledTimes(2);
      expect(publishScreenShare).toHaveBeenLastCalledWith(mockRoomInstance, DEFAULT_SCREEN_SHARE_SETTINGS, false);
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetScreenShareAudioFailed, payload: true });
    });

    it('rethrows other publish errors', async () => {
      vi.mocked(publishScreenShare).mockRejectedValueOnce(new Error('boom'));
      await expect(toggleScreenShareUnified(createMockDeps())).rejects.toThrow('boom');
      expect(publishScreenShare).toHaveBeenCalledTimes(1);
    });

    it('stops sharing with setScreenShareEnabled(false) when already sharing', async () => {
      mockLocalParticipant.isScreenShareEnabled = true;
      await toggleScreenShareUnified(createMockDeps());

      expect(mockLocalParticipant.setScreenShareEnabled).toHaveBeenCalledWith(false);
      expect(publishScreenShare).not.toHaveBeenCalled();
    });
  });
});

describe('voiceActions resilience (#309)', () => {
  const params = {
    channelId: 'ch-1',
    channelName: 'General',
    communityId: 'c1',
    isPrivate: false,
    createdAt: '2025-01-01',
    user: { id: 'user-1', username: 'testuser', displayName: 'Test User' },
    connectionInfo: { url: 'ws://localhost:7880' },
  };

  /** Deps whose voice state is "connecting" (nothing joined yet). */
  function connectingDeps() {
    const deps = createMockDeps({ channelId: null, room: null });
    const base = deps.getVoiceState();
    return { ...deps, getVoiceState: () => ({ ...base, isConnected: false, isConnecting: true }) };
  }

  beforeEach(() => {
    vi.clearAllMocks();
    mockRoomInstance.connect.mockResolvedValue(undefined);
    mockRoomInstance.disconnect.mockResolvedValue(undefined);
    mockLocalParticipant.setMicrophoneEnabled.mockResolvedValue(undefined);
    mockLocalParticipant.isMicrophoneEnabled = true;
    vi.mocked(getCachedItem).mockReturnValue(null);
    vi.mocked(voicePresenceControllerLeavePresence).mockResolvedValue(undefined as never);
  });

  describe('leave', () => {
    it('updates the UI and disconnects LiveKit without waiting for the REST leave', async () => {
      // A REST leave that never answers (dead network)
      vi.mocked(voicePresenceControllerLeavePresence).mockReturnValue(new Promise(() => {}) as never);
      const deps = createMockDeps();

      await leaveVoiceChannel(deps);

      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetDisconnected });
      expect(deps.setRoom).toHaveBeenCalledWith(null);
      expect(mockRoomInstance.disconnect).toHaveBeenCalled();
      expect(playSound).toHaveBeenCalledWith('disconnected');
    });

    it('aborts the REST leave after the timeout', async () => {
      vi.useFakeTimers();
      try {
        let signal: AbortSignal | undefined;
        vi.mocked(voicePresenceControllerLeavePresence).mockImplementation(((opts: { signal: AbortSignal }) => {
          signal = opts.signal;
          return new Promise(() => {});
        }) as never);

        await leaveVoiceChannel(createMockDeps());
        expect(signal?.aborted).toBe(false);

        await vi.advanceTimersByTimeAsync(LEAVE_REST_TIMEOUT_MS - 1);
        expect(signal?.aborted).toBe(false);
        await vi.advanceTimersByTimeAsync(1);
        expect(signal?.aborted).toBe(true);
      } finally {
        vi.useRealTimers();
      }
    });

    it('updates the UI before LiveKit finishes disconnecting', async () => {
      let finishDisconnect: () => void = () => {};
      mockRoomInstance.disconnect.mockReturnValueOnce(new Promise<void>((resolve) => { finishDisconnect = resolve; }));
      const deps = createMockDeps();

      const leaving = leaveVoiceChannel(deps);
      await vi.waitFor(() => expect(mockRoomInstance.disconnect).toHaveBeenCalled());
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetDisconnected });

      finishDisconnect();
      await leaving;
    });

    it('cancels a running rejoin loop', async () => {
      const cancel = vi.fn();
      setVoiceReconnectCanceller(cancel);

      await leaveVoiceChannel(createMockDeps());

      expect(cancel).toHaveBeenCalled();
    });
  });

  describe('the in-a-call mark that holds web updates back', () => {
    beforeEach(() => setUpdateDeferred(false));

    it('is set while a join connects, and stays once connected', async () => {
      let connected: () => void = () => {};
      mockRoomInstance.connect.mockReturnValueOnce(new Promise<void>((resolve) => { connected = resolve; }));
      const joining = joinVoiceChannel(params, connectingDeps());
      expect(isUpdateDeferred()).toBe(true);
      await vi.waitFor(() => expect(mockRoomInstance.connect).toHaveBeenCalled());
      connected();
      await joining;
      expect(isUpdateDeferred()).toBe(true);
      setUpdateDeferred(false);
    });

    it.each([
      ['channel', () => joinVoiceChannel(params, connectingDeps()), livekitControllerGenerateToken],
      ['DM', () => joinDmVoice(dmParams, connectingDeps()), livekitControllerGenerateDmToken],
    ])('is cleared when a %s join fails', async (_kind, join, token) => {
      vi.mocked(token).mockRejectedValueOnce(new Error('no token'));
      const joining = join();
      expect(isUpdateDeferred()).toBe(true);
      await expect(joining).rejects.toThrow('no token');
      expect(isUpdateDeferred()).toBe(false);
    });

    it('stays when an automatic rejoin attempt fails: the call is still reconnecting', async () => {
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce(new Error('offline'));
      await expect(joinVoiceChannel({ ...params, quiet: true }, connectingDeps())).rejects.toThrow('offline');
      expect(isUpdateDeferred()).toBe(true);
      setUpdateDeferred(false);
    });

    it('is cleared when the join is cancelled', () => {
      beginJoin({ kind: 'user', channelId: 'ch-1' });
      cancelPendingJoin();
      expect(isUpdateDeferred()).toBe(false);
    });

    it('stays while the old call is left for the new one', async () => {
      const join = beginJoin({ kind: 'user', channelId: 'ch-2' })!;
      await leaveVoiceChannel(createMockDeps(), { keepPendingJoin: true });
      expect(isUpdateDeferred()).toBe(true);
      endJoin(join);
      await leaveVoiceChannel(createMockDeps());
      expect(isUpdateDeferred()).toBe(false);
    });
  });

  describe('cancellable join', () => {
    it('a session that ends while connecting drops the room and never opens the mic', async () => {
      let connected: () => void = () => {};
      mockRoomInstance.connect.mockReturnValueOnce(
        new Promise<void>((resolve) => { connected = resolve; }),
      );
      const deps = connectingDeps();
      const joining = joinVoiceChannel(params, deps);
      await vi.waitFor(() => expect(mockRoomInstance.connect).toHaveBeenCalled());

      const { endLocalSession } = await import('../../utils/endLocalSession');
      endLocalSession({ clear: vi.fn(), removeQueries: vi.fn(), setQueryData: vi.fn() } as never);
      connected();
      await joining;

      expect(mockRoomInstance.disconnect).toHaveBeenCalled();
      expect(mockLocalParticipant.setMicrophoneEnabled).not.toHaveBeenCalledWith(true, expect.anything());
      expect(deps.setRoom).not.toHaveBeenCalledWith(expect.anything());
    });

    it('leave during "Connecting…" cancels the join', async () => {
      let rejectConnect: (e: Error) => void = () => {};
      mockRoomInstance.connect.mockReturnValueOnce(
        new Promise<void>((_, reject) => { rejectConnect = reject; }),
      );
      // room.disconnect() aborts room.connect()
      mockRoomInstance.disconnect.mockImplementationOnce(async () => {
        rejectConnect(new Error('Client initiated disconnect'));
      });
      const deps = connectingDeps();

      const joining = joinVoiceChannel(params, deps);
      await vi.waitFor(() => expect(mockRoomInstance.connect).toHaveBeenCalled());
      expect(getPendingJoin()).not.toBeNull();

      await leaveVoiceChannel(deps);
      await expect(joining).resolves.toBeUndefined();

      expect(mockRoomInstance.disconnect).toHaveBeenCalled();
      expect(deps.dispatch).toHaveBeenCalledWith({ type: VoiceActionType.SetDisconnected });
      const types = deps.dispatch.mock.calls.map(([a]) => a.type);
      expect(types).not.toContain(VoiceActionType.SetConnected);
      expect(types).not.toContain(VoiceActionType.SetConnectionError);
      expect(voicePresenceControllerJoinPresence).not.toHaveBeenCalled();
      // Nothing was joined, so nothing to leave on the server and no hang-up sound
      expect(voicePresenceControllerLeavePresence).not.toHaveBeenCalled();
      expect(playSound).not.toHaveBeenCalled();
      expect(getPendingJoin()).toBeNull();
    });

    it('leave while the token is being fetched cancels before connecting', async () => {
      let resolveToken: (v: unknown) => void = () => {};
      vi.mocked(livekitControllerGenerateToken).mockReturnValueOnce(
        new Promise((resolve) => { resolveToken = resolve; }) as never,
      );
      const deps = connectingDeps();

      const joining = joinVoiceChannel(params, deps);
      await leaveVoiceChannel(deps);
      resolveToken({ data: { token: 'mock-token' } });
      await joining;

      expect(mockRoomInstance.connect).not.toHaveBeenCalled();
      expect(deps.dispatch.mock.calls.map(([a]) => a.type)).not.toContain(VoiceActionType.SetConnected);
    });

    it('ignores a second join while one is pending (double-click)', async () => {
      let resolveToken: (v: unknown) => void = () => {};
      vi.mocked(livekitControllerGenerateToken).mockReturnValueOnce(
        new Promise((resolve) => { resolveToken = resolve; }) as never,
      );
      const deps = connectingDeps();

      const first = joinVoiceChannel(params, deps);
      const second = joinVoiceChannel(params, deps);
      await second;
      expect(livekitControllerGenerateToken).toHaveBeenCalledTimes(1);

      resolveToken({ data: { token: 'mock-token' } });
      await first;
      expect(mockRoomInstance.connect).toHaveBeenCalledTimes(1);
      expect(getPendingJoin()).toBeNull();
    });

    it('a DM join is guarded the same way', async () => {
      let resolveToken: (v: unknown) => void = () => {};
      const { livekitControllerGenerateDmToken } = await import('../../api-client/sdk.gen');
      vi.mocked(livekitControllerGenerateDmToken).mockReturnValueOnce(
        new Promise((resolve) => { resolveToken = resolve; }) as never,
      );
      const deps = connectingDeps();
      const dmParams = { dmGroupId: 'dm-1', dmGroupName: 'DM', user: params.user, connectionInfo: params.connectionInfo };

      const first = joinDmVoice(dmParams, deps);
      await joinDmVoice(dmParams, deps);
      expect(livekitControllerGenerateDmToken).toHaveBeenCalledTimes(1);

      resolveToken({ data: { token: 'mock-dm-token' } });
      await first;
    });
  });

  describe('presence registration after connecting (review #1)', () => {
    /** Deps whose room is real state: setRoom changes what getRoom returns. */
    function statefulDeps(extra: Partial<VoiceState> = {}) {
      const base = createMockDeps({ room: null });
      let room: Room | null = null;
      let state = base.getVoiceState();
      state = { ...state, ...extra };
      return {
        ...base,
        getVoiceState: () => state,
        setVoiceState: (patch: Partial<VoiceState>) => { state = { ...state, ...patch }; },
        getRoom: () => room,
        setRoom: vi.fn((r: Room | null) => { room = r; }),
      };
    }
    const savedConnection = () =>
      vi.mocked(setCachedItem).mock.calls.filter(([key]) => key === 'semaphore_voice_connection');

    it('hang-up while presence is registering: no saved connection, no connect sound, and the late join is undone', async () => {
      let resolvePresence: () => void = () => {};
      vi.mocked(voicePresenceControllerJoinPresence).mockReturnValueOnce(
        new Promise<void>((resolve) => { resolvePresence = resolve; }) as never,
      );
      const deps = statefulDeps();

      const joining = joinVoiceChannel(params, deps);
      await vi.waitFor(() => expect(voicePresenceControllerJoinPresence).toHaveBeenCalled());

      await leaveVoiceChannel(deps);
      expect(voicePresenceControllerLeavePresence).toHaveBeenCalledTimes(1);

      resolvePresence();
      await joining;

      expect(savedConnection()).toHaveLength(0);
      expect(playSound).not.toHaveBeenCalledWith('connected');
      // The leave after the late presence join undoes it
      expect(voicePresenceControllerLeavePresence).toHaveBeenCalledTimes(2);
      expect(
        vi.mocked(voicePresenceControllerJoinPresence).mock.invocationCallOrder[0],
      ).toBeLessThan(vi.mocked(voicePresenceControllerLeavePresence).mock.invocationCallOrder[1]);
    });

    it('no compensating leave when the late presence request failed', async () => {
      let rejectPresence: (e: unknown) => void = () => {};
      vi.mocked(voicePresenceControllerJoinPresence).mockReturnValueOnce(
        new Promise<void>((_, reject) => { rejectPresence = reject; }) as never,
      );
      const deps = statefulDeps();

      const joining = joinVoiceChannel(params, deps);
      await vi.waitFor(() => expect(voicePresenceControllerJoinPresence).toHaveBeenCalled());
      await leaveVoiceChannel(deps);
      rejectPresence(new Error('offline'));
      await joining;

      expect(voicePresenceControllerLeavePresence).toHaveBeenCalledTimes(1);
      expect(savedConnection()).toHaveLength(0);
    });

    it('a duplicate identity in that window: nothing saved, and no leave (the other device is in the channel)', async () => {
      let resolvePresence: () => void = () => {};
      vi.mocked(voicePresenceControllerJoinPresence).mockReturnValueOnce(
        new Promise<void>((resolve) => { resolvePresence = resolve; }) as never,
      );
      const deps = statefulDeps();

      const joining = joinVoiceChannel(params, deps);
      await vi.waitFor(() => expect(voicePresenceControllerJoinPresence).toHaveBeenCalled());

      await endVoiceSession(VoiceEndReason.DuplicateIdentity, deps);
      deps.setVoiceState({
        isConnected: false,
        lastEnded: { reason: VoiceEndReason.DuplicateIdentity, error: null, at: Date.now() },
      });
      resolvePresence();
      await joining;

      expect(savedConnection()).toHaveLength(0);
      expect(voicePresenceControllerLeavePresence).not.toHaveBeenCalled();
    });

    it('frees the join slot during the presence request, so another channel can be joined', async () => {
      let resolvePresence: () => void = () => {};
      vi.mocked(voicePresenceControllerJoinPresence).mockReturnValueOnce(
        new Promise<void>((resolve) => { resolvePresence = resolve; }) as never,
      );
      const deps = statefulDeps();

      const first = joinVoiceChannel(params, deps);
      await vi.waitFor(() => expect(voicePresenceControllerJoinPresence).toHaveBeenCalled());
      expect(getPendingJoin()).toBeNull();

      await joinVoiceChannel({ ...params, channelId: 'ch-2' }, deps);
      expect(livekitControllerGenerateToken).toHaveBeenCalledTimes(2);

      resolvePresence();
      await first;
      // The first join lost its room to the second: it doesn't save itself
      expect(savedConnection().map(([, v]) => (v as { channelId: string }).channelId)).toEqual(['ch-2']);
    });

    it('gives the presence request a timeout and still completes the join', async () => {
      vi.useFakeTimers();
      try {
        let signal: AbortSignal | undefined;
        vi.mocked(voicePresenceControllerJoinPresence).mockImplementationOnce(((opts: { signal: AbortSignal }) => {
          signal = opts.signal;
          return new Promise((_, reject) => opts.signal.addEventListener('abort', () => reject(new Error('aborted'))));
        }) as never);
        const deps = statefulDeps();

        const joining = joinVoiceChannel(params, deps);
        await vi.advanceTimersByTimeAsync(JOIN_PRESENCE_TIMEOUT_MS - 1);
        expect(signal?.aborted).toBe(false);
        await vi.advanceTimersByTimeAsync(1);
        await joining;

        expect(signal?.aborted).toBe(true);
        expect(savedConnection()).toHaveLength(1);
        expect(playSound).toHaveBeenCalledWith('connected');
      } finally {
        vi.useRealTimers();
      }
    });
  });

  describe('deafened rejoin (review #3)', () => {
    it('restores the deafen state through the deafen endpoint, not its own metadata', async () => {
      const deps = createMockDeps({ isDeafened: true });

      await joinVoiceChannel({ ...params, quiet: true, startMuted: true }, deps);

      expect(mockLocalParticipant.setMetadata).not.toHaveBeenCalled();
      expect(voicePresenceControllerUpdateDeafenState).toHaveBeenCalledWith({
        path: { channelId: 'ch-1' },
        body: { isDeafened: true },
      });
    });

    it('a failing deafen endpoint does not fail the join', async () => {
      vi.mocked(voicePresenceControllerUpdateDeafenState).mockRejectedValueOnce(new Error('offline'));
      const deps = createMockDeps({ isDeafened: true });

      await expect(joinVoiceChannel({ ...params, quiet: true, startMuted: true }, deps)).resolves.toBeUndefined();
      expect(deps.dispatch).not.toHaveBeenCalledWith(
        expect.objectContaining({ type: VoiceActionType.SetConnectionError }),
      );
    });

    it('a DM rejoin while deafened restores it through the DM deafen endpoint', async () => {
      const deps = createMockDeps({ isDeafened: true });
      await joinDmVoice(
        { dmGroupId: 'dm-1', dmGroupName: 'DM', user: params.user, connectionInfo: params.connectionInfo, quiet: true },
        deps,
      );
      expect(mockLocalParticipant.setMetadata).not.toHaveBeenCalled();
      expect(dmVoicePresenceControllerUpdateDmDeafenState).toHaveBeenCalledWith({
        path: { dmGroupId: 'dm-1' },
        body: { isDeafened: true },
      });
    });

    it('a failing DM deafen endpoint does not fail the DM join', async () => {
      vi.mocked(dmVoicePresenceControllerUpdateDmDeafenState).mockRejectedValueOnce(new Error('offline'));
      const deps = createMockDeps({ isDeafened: true });

      await expect(
        joinDmVoice(
          { dmGroupId: 'dm-1', dmGroupName: 'DM', user: params.user, connectionInfo: params.connectionInfo, quiet: true },
          deps,
        ),
      ).resolves.toBeUndefined();
      expect(deps.dispatch).toHaveBeenCalledWith(
        expect.objectContaining({ type: VoiceActionType.SetDmConnected }),
      );
    });

    it('not deafened: no metadata and no deafen update', async () => {
      await joinVoiceChannel(params, createMockDeps());
      await joinDmVoice(
        { dmGroupId: 'dm-1', dmGroupName: 'DM', user: params.user, connectionInfo: params.connectionInfo, quiet: true },
        createMockDeps(),
      );
      expect(mockLocalParticipant.setMetadata).not.toHaveBeenCalled();
      expect(voicePresenceControllerUpdateDeafenState).not.toHaveBeenCalled();
      expect(dmVoicePresenceControllerUpdateDmDeafenState).not.toHaveBeenCalled();
    });
  });

  describe('join attempts: log, notice and report (PR B)', () => {
    beforeEach(() => {
      resetJoinAttempts();
      resetJoinFailureReporting();
      vi.mocked(voiceDiagnosticsControllerReportJoinFailure).mockClear();
    });

    it('a failed user join shows the classified notice with the channel to retry, and is logged and reported', async () => {
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce({ statusCode: 403, message: 'Forbidden resource' });
      const deps = createMockDeps();

      await expect(joinVoiceChannel(params, deps)).rejects.toBeDefined();

      expect(deps.dispatch).toHaveBeenCalledWith({
        type: VoiceActionType.SetJoinFailure,
        payload: {
          kind: VoiceFailureKind.Permission,
          error: 'Forbidden resource',
          target: {
            type: 'channel',
            channelId: 'ch-1',
            channelName: 'General',
            communityId: 'c1',
            isPrivate: false,
            createdAt: '2025-01-01',
          },
        },
      });
      expect(getJoinAttempts().slice(-1)[0]).toMatchObject({
        outcome: 'failed',
        errorKind: VoiceFailureKind.Permission,
        target: { type: 'channel', channelId: 'ch-1' },
        quiet: false,
      });
      expect(voiceDiagnosticsControllerReportJoinFailure).toHaveBeenCalledTimes(1);
    });

    it('a LiveKit pc failure is classified as media unreachable', async () => {
      mockRoomInstance.connect.mockRejectedValueOnce(
        Object.assign(new Error('could not establish pc connection'), { name: 'ConnectionError', reason: 2 }),
      );
      const deps = createMockDeps();

      await expect(joinVoiceChannel(params, deps)).rejects.toBeDefined();
      expect(deps.dispatch).toHaveBeenCalledWith(
        expect.objectContaining({
          type: VoiceActionType.SetJoinFailure,
          payload: expect.objectContaining({ kind: VoiceFailureKind.MediaUnreachable }),
        }),
      );
    });

    it('an automatic rejoin failure is logged and reported, but shows no join notice', async () => {
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce(new TypeError('Failed to fetch'));
      const deps = createMockDeps();

      await expect(joinVoiceChannel({ ...params, quiet: true }, deps)).rejects.toBeDefined();
      expect(deps.dispatch.mock.calls.map(([a]) => a.type)).not.toContain(VoiceActionType.SetJoinFailure);
      expect(getJoinAttempts().slice(-1)[0]).toMatchObject({ outcome: 'failed', quiet: true });
      expect(voiceDiagnosticsControllerReportJoinFailure).toHaveBeenCalledTimes(1);
    });

    it('a DM join failure targets the DM', async () => {
      const { livekitControllerGenerateDmToken } = await import('../../api-client/sdk.gen');
      vi.mocked(livekitControllerGenerateDmToken).mockRejectedValueOnce({ statusCode: 500, message: 'boom' });
      const deps = createMockDeps();

      await expect(
        joinDmVoice({ dmGroupId: 'dm-1', dmGroupName: 'Alice', user: params.user, connectionInfo: params.connectionInfo }, deps),
      ).rejects.toBeDefined();
      expect(deps.dispatch).toHaveBeenCalledWith({
        type: VoiceActionType.SetJoinFailure,
        payload: { kind: VoiceFailureKind.ServerError, error: 'boom', target: { type: 'dm', dmGroupId: 'dm-1', dmGroupName: 'Alice' } },
      });
    });

    it('a failed muted join is retried muted (channel and DM)', async () => {
      const { livekitControllerGenerateDmToken } = await import('../../api-client/sdk.gen');
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce({ statusCode: 500, message: 'boom' });
      vi.mocked(livekitControllerGenerateDmToken).mockRejectedValueOnce({ statusCode: 500, message: 'boom' });
      const deps = createMockDeps();

      await expect(joinVoiceChannel({ ...params, startMuted: true }, deps)).rejects.toBeDefined();
      await expect(
        joinDmVoice(
          { dmGroupId: 'dm-1', dmGroupName: 'Alice', user: params.user, connectionInfo: params.connectionInfo, startMuted: true },
          deps,
        ),
      ).rejects.toBeDefined();

      const targets = deps.dispatch.mock.calls
        .map(([a]) => a)
        .filter((a) => a.type === VoiceActionType.SetJoinFailure)
        .map((a) => a.payload.target);
      expect(targets).toEqual([
        expect.objectContaining({ type: 'channel', startMuted: true }),
        expect.objectContaining({ type: 'dm', startMuted: true }),
      ]);
    });

    it('a successful join is logged, then gets its ICE summary', async () => {
      vi.useFakeTimers();
      try {
        await joinVoiceChannel(params, createMockDeps());
        expect(getJoinAttempts().slice(-1)[0]).toMatchObject({ outcome: 'success', target: { type: 'channel', channelId: 'ch-1' } });
        await vi.advanceTimersByTimeAsync(ICE_SUMMARY_DELAY_MS);
        // The mock room has no engine: the summary is recorded as unknown
        expect(getJoinAttempts().slice(-1)[0].ice).toBeNull();
        expect(voiceDiagnosticsControllerReportJoinFailure).not.toHaveBeenCalled();
      } finally {
        vi.useRealTimers();
      }
    });

    it('a cancelled join is logged as cancelled, with no notice or report', async () => {
      let resolveToken: (v: unknown) => void = () => {};
      vi.mocked(livekitControllerGenerateToken).mockReturnValueOnce(
        new Promise((resolve) => { resolveToken = resolve; }) as never,
      );
      const deps = createMockDeps({ channelId: null, room: null });
      const joining = joinVoiceChannel(params, deps);
      await leaveVoiceChannel(deps);
      resolveToken({ data: { token: 'mock-token' } });
      await joining;

      expect(getJoinAttempts().slice(-1)[0]).toMatchObject({ outcome: 'cancelled' });
      expect(deps.dispatch.mock.calls.map(([a]) => a.type)).not.toContain(VoiceActionType.SetJoinFailure);
      expect(voiceDiagnosticsControllerReportJoinFailure).not.toHaveBeenCalled();
    });

    it('a broken reporter never changes how the join fails', async () => {
      vi.mocked(voiceDiagnosticsControllerReportJoinFailure).mockImplementationOnce(() => {
        throw new Error('reporter bug');
      });
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce(new Error('Token failed'));
      await expect(joinVoiceChannel(params, createMockDeps())).rejects.toThrow('Token failed');
    });
  });

  describe('token endpoint errors reach the rejoin loop unchanged', () => {
    it.each([401, 403, 404, 503])('rethrows the %i API body as is', async (statusCode) => {
      const body = { statusCode, message: 'nope', error: 'x' };
      vi.mocked(livekitControllerGenerateToken).mockRejectedValueOnce(body);
      const deps = createMockDeps();

      await expect(joinVoiceChannel({ ...params, quiet: true }, deps)).rejects.toBe(body);
      expect(mockRoomInstance.connect).not.toHaveBeenCalled();
      expect(getPendingJoin()).toBeNull();
    });
  });

  describe('quiet rejoin', () => {
    it('dropping the dead room skips the REST leave, sounds and state reset', async () => {
      const deps = createMockDeps();

      await discardRoomForRejoin(deps);

      expect(mockRoomInstance.disconnect).toHaveBeenCalled();
      expect(deps.setRoom).toHaveBeenCalledWith(null);
      expect(voicePresenceControllerLeavePresence).not.toHaveBeenCalled();
      expect(playSound).not.toHaveBeenCalled();
      expect(deps.dispatch).not.toHaveBeenCalled();
    });

    it('a quiet join plays no connect sound', async () => {
      const deps = createMockDeps();

      await joinVoiceChannel({ ...params, quiet: true }, deps);

      expect(deps.dispatch).toHaveBeenCalledWith(expect.objectContaining({ type: VoiceActionType.SetConnected }));
      expect(playSound).not.toHaveBeenCalled();
    });

    it('a normal join plays the connect sound', async () => {
      await joinVoiceChannel(params, createMockDeps());
      expect(playSound).toHaveBeenCalledWith('connected');
    });

    it('a DM rejoin keeps the mic muted', async () => {
      const deps = createMockDeps();
      await joinDmVoice(
        { dmGroupId: 'dm-1', dmGroupName: 'DM', user: params.user, connectionInfo: params.connectionInfo, startMuted: true, quiet: true },
        deps,
      );
      expect(mockLocalParticipant.setMicrophoneEnabled).toHaveBeenCalledWith(false);
      expect(mockLocalParticipant.setMicrophoneEnabled).not.toHaveBeenCalledWith(true, expect.anything());
    });
  });

  describe('endVoiceSession', () => {
    it('ends the call with the reason and no REST leave', async () => {
      const deps = createMockDeps();

      await endVoiceSession(VoiceEndReason.DuplicateIdentity, deps);

      expect(deps.dispatch).toHaveBeenCalledWith({
        type: VoiceActionType.SetDisconnected,
        payload: { reason: VoiceEndReason.DuplicateIdentity, error: null },
      });
      expect(deps.setRoom).toHaveBeenCalledWith(null);
      expect(mockRoomInstance.disconnect).toHaveBeenCalled();
      expect(voicePresenceControllerLeavePresence).not.toHaveBeenCalled();
    });
  });

  describe('endVoiceSession with the mic off', () => {
    it('passes that on, for a Retry', async () => {
      const deps = createMockDeps();

      await endVoiceSession(VoiceEndReason.ReconnectFailed, deps, null, true);

      expect(deps.dispatch).toHaveBeenCalledWith({
        type: VoiceActionType.SetDisconnected,
        payload: { reason: VoiceEndReason.ReconnectFailed, error: null, startMuted: true },
      });
    });
  });

  describe('mic enable timeout', () => {
    it('turns the mic off again when the enable succeeds after the timeout', async () => {
      vi.useFakeTimers();
      try {
        let resolveMic: () => void = () => {};
        mockLocalParticipant.setMicrophoneEnabled.mockImplementationOnce(
          () => new Promise<void>((resolve) => { resolveMic = resolve; }),
        );
        const deps = createMockDeps();

        const joining = joinVoiceChannel(params, deps);
        await vi.advanceTimersByTimeAsync(MIC_ENABLE_TIMEOUT_MS);
        await joining;
        expect(mockLocalParticipant.setMicrophoneEnabled).toHaveBeenCalledTimes(1);

        // The enable lands late: the user was told they joined muted
        mockLocalParticipant.isMicrophoneEnabled = true;
        resolveMic();
        await vi.advanceTimersByTimeAsync(0);

        expect(mockLocalParticipant.setMicrophoneEnabled).toHaveBeenLastCalledWith(false);
      } finally {
        vi.useRealTimers();
      }
    });

    it('leaves the mic on when the user unmuted after the timeout', async () => {
      vi.useFakeTimers();
      try {
        let resolveMic: () => void = () => {};
        mockLocalParticipant.setMicrophoneEnabled.mockImplementationOnce(
          () => new Promise<void>((resolve) => { resolveMic = resolve; }),
        );
        mockLocalParticipant.isMicrophoneEnabled = false;
        let joinedRoom: Room | null = null;
        const deps = { ...createMockDeps(), setRoom: vi.fn((r: Room | null) => { if (r) joinedRoom = r; }) };

        const joining = joinVoiceChannel(params, deps);
        await vi.advanceTimersByTimeAsync(MIC_ENABLE_TIMEOUT_MS);
        await joining;

        // The user unmutes on purpose
        await toggleMicrophone({ ...createMockDeps(), getRoom: () => joinedRoom });
        const callsAfterUnmute = mockLocalParticipant.setMicrophoneEnabled.mock.calls.length;

        mockLocalParticipant.isMicrophoneEnabled = true;
        resolveMic();
        await vi.advanceTimersByTimeAsync(0);

        expect(mockLocalParticipant.setMicrophoneEnabled.mock.calls.length).toBe(callsAfterUnmute);
      } finally {
        vi.useRealTimers();
      }
    });

    it('clears the timeout when the mic enables in time', async () => {
      vi.useFakeTimers();
      try {
        await joinVoiceChannel(params, createMockDeps());
        // The cached channel (read for its bitrate) has its own expiry timer
        queryClient.clear();
        // Only the delayed ICE-summary read is left
        expect(vi.getTimerCount()).toBe(1);
        await vi.advanceTimersByTimeAsync(ICE_SUMMARY_DELAY_MS);
        expect(vi.getTimerCount()).toBe(0);
      } finally {
        vi.useRealTimers();
      }
    });
  });
});

describe('canPublishMicrophone', () => {
  it.each([
    [undefined, true],
    [{ canPublish: true }, true],
    [{ canPublish: true, canPublishSources: [] }, true],
    [{ canPublish: true, canPublishSources: [2] }, true],
    [{ canPublish: false }, false],
    [{ canPublish: true, canPublishSources: [1] }, false],
  ])('%o → %s', (permissions, expected) => {
    expect(canPublishMicrophone(permissions)).toBe(expected);
  });
});

const channelParams = {
  channelId: 'ch-1',
  channelName: 'General',
  communityId: 'c1',
  isPrivate: false,
  createdAt: '2025-01-01',
  user: { id: 'user-1', username: 'testuser' },
  connectionInfo: { url: 'ws://localhost:7880' },
};

const dmParams = {
  dmGroupId: 'dm-1',
  dmGroupName: 'Pals',
  user: { id: 'user-1', username: 'testuser' },
  connectionInfo: { url: 'ws://localhost:7880' },
};

/** What LiveKit throws when the media connection does not come up. */
function pcTimeout(): Error {
  return new Error('could not establish pc connection');
}

describe('getting back into a call (#309)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    resetJoinAttempts();
    resetJoinFailureReporting();
    mockRoomInstance.connect.mockReset().mockResolvedValue(undefined);
    vi.mocked(getCachedItem).mockReturnValue(null);
    vi.mocked(livekitControllerGenerateToken)
      .mockReset()
      .mockResolvedValue({ data: { token: 'mock-token' } } as never);
    vi.mocked(livekitControllerGenerateDmToken)
      .mockReset()
      .mockResolvedValue({ data: { token: 'mock-dm-token' } } as never);
  });

  afterEach(() => {
    delete (mockRoomInstance as { engine?: unknown }).engine;
    vi.useRealTimers();
  });

  it.each([
    ['channel', livekitControllerGenerateToken, () => joinVoiceChannel(channelParams, createMockDeps())],
    ['DM', livekitControllerGenerateDmToken, () => joinDmVoice(dmParams, createMockDeps())],
  ])('a %s token request that never answers fails the join and frees the join slot', async (_name, request, join) => {
    vi.mocked(request).mockReturnValueOnce(new Promise(() => {}) as never);
    const failed = expect(join()).rejects.toThrow('timed out');
    await vi.advanceTimersByTimeAsync(TOKEN_REQUEST_TIMEOUT_MS);
    await failed;

    expect(getPendingJoin()).toBeNull();
    expect(getJoinAttempts()[getJoinAttempts().length - 1]?.errorKind).toBe(VoiceFailureKind.ServerUnreachable);
    const signal = vi.mocked(request).mock.calls[0][0]!.signal!;
    expect(signal.aborted).toBe(true);
    await join();
    expect(request).toHaveBeenCalledTimes(2);
  });

  it('leaves a timed-out token request retryable for the rejoin loop', async () => {
    vi.mocked(livekitControllerGenerateToken).mockReturnValueOnce(new Promise(() => {}) as never);
    const error = joinVoiceChannel({ ...channelParams, quiet: true }, createMockDeps()).catch((e: unknown) => e);
    await vi.advanceTimersByTimeAsync(TOKEN_REQUEST_TIMEOUT_MS);
    expect(definitiveRejoinFailure(await error)).toBeNull();
  });

  it('a hang-up stops the token request', async () => {
    vi.mocked(livekitControllerGenerateToken).mockReturnValueOnce(new Promise(() => {}) as never);
    const deps = createMockDeps({ room: null });
    const join = joinVoiceChannel(channelParams, deps);
    await vi.advanceTimersByTimeAsync(0);
    await leaveVoiceChannel(deps);
    await join;

    expect(vi.mocked(livekitControllerGenerateToken).mock.calls[0][0]!.signal!.aborted).toBe(true);
    expect(mockRoomInstance.connect).not.toHaveBeenCalled();
  });

  describe('forced relay', () => {
    const connectOptions = (call: number) => mockRoomInstance.connect.mock.calls[call][2];
    const failOnce = async () => {
      mockRoomInstance.connect.mockRejectedValueOnce(pcTimeout());
      await expect(joinVoiceChannel(channelParams, createMockDeps())).rejects.toThrow();
    };

    it('tries every route after media could not get through to the same channel', async () => {
      await failOnce();
      await joinVoiceChannel(channelParams, createMockDeps());

      expect(connectOptions(0)).toEqual({ autoSubscribe: false });
      expect(connectOptions(1)).toEqual({ autoSubscribe: false, rtcConfig: { iceTransportPolicy: 'all' } });
    });

    it('leaves another target alone', async () => {
      await failOnce();
      await joinDmVoice(dmParams, createMockDeps());
      expect(connectOptions(1)).toEqual({ autoSubscribe: false });
    });

    it('obeys the server again once LiveKit has forgotten', async () => {
      await failOnce();
      await vi.advanceTimersByTimeAsync(FORCED_RELAY_MEMORY_MS);
      await joinVoiceChannel(channelParams, createMockDeps());
      expect(connectOptions(1)).toEqual({ autoSubscribe: false });
    });
  });

  it('reports candidate types and the forced relay of a failed connect, and no addresses or credentials', async () => {
    const stats = new Map<string, Record<string, unknown>>([
      ['L1', { id: 'L1', type: 'local-candidate', candidateType: 'relay', protocol: 'udp', address: '203.0.113.7' }],
      ['L2', { id: 'L2', type: 'local-candidate', candidateType: 'host', protocol: 'udp', address: '192.168.1.20' }],
    ]);
    let open = true;
    (mockRoomInstance as { engine?: unknown }).engine = {
      clientConfiguration: { forceRelay: 2 },
      rtcConfig: { iceServers: [{ urls: 'turn:turn.example', username: 'turn-user', credential: 'turn-secret' }] },
      // A failed connect closes the peer connections: nothing to read afterwards.
      pcManager: { publisher: { getStats: async () => (open ? stats : new Map()) } },
    };
    mockRoomInstance.connect.mockImplementationOnce(
      () =>
        new Promise((_, reject) =>
          setTimeout(() => {
            open = false;
            reject(pcTimeout());
          }, 15_000),
        ),
    );

    const failed = expect(joinVoiceChannel(channelParams, createMockDeps())).rejects.toThrow();
    await vi.advanceTimersByTimeAsync(15_000);
    await failed;

    const body = vi.mocked(voiceDiagnosticsControllerReportJoinFailure).mock.calls[0][0].body;
    expect(body.candidateTypes).toEqual(['relay', 'host']);
    expect(body.forcedRelay).toBe(true);
    expect(JSON.stringify(body)).not.toMatch(/203\.0\.113\.7|192\.168|turn-user|turn-secret/);
  });
});

describe('microphone after a reconnect', () => {
  const settings = (inputMode: string) =>
    vi.mocked(getCachedItem).mockImplementation(((key: string) =>
      key === 'semaphore_voice_settings' ? { inputMode } : null) as never);

  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers();
    Object.keys(roomEventHandlers).forEach((key) => delete roomEventHandlers[key]);
    mockRoomInstance.connect.mockReset().mockResolvedValue(undefined);
    mockLocalParticipant.setMicrophoneEnabled.mockReset().mockResolvedValue(undefined);
    mockLocalParticipant.getTrackPublication.mockReturnValue(null);
    mockLocalParticipant.trackPublications.clear();
    mockLocalParticipant.isMicrophoneEnabled = true;
    vi.mocked(getCachedItem).mockReturnValue(null);
    Object.assign(mockRoomInstance.localParticipant, { permissions: undefined });
    setCallMicMuted(false);
    setMicTurnedOff(false);
  });

  afterEach(() => {
    mockLocalParticipant.getTrackPublication.mockReturnValue(null);
    mockLocalParticipant.trackPublications.clear();
    setMicTurnedOff(false);
    vi.useRealTimers();
  });

  type Deps = ReturnType<typeof createMockDeps>;

  async function joined(options: Parameters<typeof createMockDeps>[0] = {}) {
    const deps = createMockDeps(options);
    await joinVoiceChannel(channelParams, deps);
    mockLocalParticipant.setMicrophoneEnabled.mockClear();
    return deps;
  }

  /** A full reconnect that leaves the mic unpublished. */
  function drop(micWasOn = true) {
    mockLocalParticipant.isMicrophoneEnabled = micWasOn;
    roomEventHandlers.reconnecting();
    mockLocalParticipant.isMicrophoneEnabled = false;
    roomEventHandlers.reconnected();
  }

  const wait = (ms = MIC_RESTORE_WAIT_MS) => vi.advanceTimersByTimeAsync(ms);
  const enabled = () => mockLocalParticipant.setMicrophoneEnabled.mock.calls.filter(([on]) => on === true);
  const publishLate = () => {
    mockLocalParticipant.getTrackPublication.mockReturnValue({} as never);
    mockLocalParticipant.isMicrophoneEnabled = true;
    roomEventHandlers.localTrackPublished();
  };
  const expectUntouched = () => {
    expect(isMicTurnedOff()).toBe(false);
    expect(enabled()).toHaveLength(0);
  };

  it('remembers the mic as off and says so, after waiting for a republish; never opens it', async () => {
    await joined();
    drop();
    await wait(MIC_RESTORE_WAIT_MS - 1);
    expect(isMicTurnedOff()).toBe(false);
    expect(isCallMicMuted()).toBe(false);
    await wait(1);
    expect(isMicTurnedOff()).toBe(true);
    expect(isCallMicMuted()).toBe(true);
    expect(enabled()).toHaveLength(0);
  });

  it('saves it as off for a recovery after a reload', async () => {
    const saved = { contextType: VoiceSessionType.Channel, channelId: 'ch-1', micMuted: false, timestamp: Date.now() };
    await joined();
    vi.mocked(getCachedItem).mockImplementation(((key: string) =>
      key === 'semaphore_voice_connection' ? saved : null) as never);
    drop();
    await wait();
    expect(setCachedItem).toHaveBeenCalledWith('semaphore_voice_connection', { ...saved, micMuted: true });
  });

  it('says nothing when the republish lands within the wait', async () => {
    await joined();
    drop();
    publishLate();
    await wait();
    expectUntouched();
    expect(isCallMicMuted()).toBe(false);
  });

  it('takes the notice away when the republish lands later, without touching the mic', async () => {
    await joined();
    drop();
    await wait();
    publishLate();
    expectUntouched();
    expect(isCallMicMuted()).toBe(false);
    expect(mockLocalParticipant.setMicrophoneEnabled).not.toHaveBeenCalled();
  });

  it('tells of the next drop too after a late republish', async () => {
    await joined();
    drop();
    await wait();
    publishLate();
    mockLocalParticipant.getTrackPublication.mockReturnValue(null);
    drop();
    await wait();
    expect(isMicTurnedOff()).toBe(true);
  });

  it('leaves a mic that was off before alone', async () => {
    await joined();
    drop(false);
    await wait();
    expectUntouched();
  });

  it('ends the wait on a press of the mic button, which does what it says', async () => {
    const deps = await joined();
    drop();
    await toggleMicrophone(deps);
    expect(enabled()).toHaveLength(1);
    // Remembered as off until the publication says otherwise.
    expect(isCallMicMuted()).toBe(true);
    publishLate();
    expect(isCallMicMuted()).toBe(false);
    mockLocalParticipant.getTrackPublication.mockReturnValue(null);
    await wait();
    expect(isMicTurnedOff()).toBe(false);
    expect(enabled()).toHaveLength(1);
  });

  it('ends the wait on a press while LiveKit is still reconnecting', async () => {
    const deps = await joined();
    mockLocalParticipant.isMicrophoneEnabled = true;
    roomEventHandlers.reconnecting();
    await toggleMicrophone(deps);
    roomEventHandlers.reconnected();
    await wait();
    expect(isMicTurnedOff()).toBe(false);
  });

  it.each([
    ['deafen', (deps: Deps) => toggleDeafenUnified(deps)],
    ['a moderator muting, even when lifted during the wait', async (deps: Deps) => cancelMicWait(deps.getRoom() as Room)],
  ])('ends the wait on %s, and keeps the mic off', async (_name, press) => {
    const deps = await joined();
    drop();
    await press(deps);
    await wait();
    expectUntouched();
    expect(isCallMicMuted()).toBe(true);
  });

  it.each([
    ['deafened', { isDeafened: true }],
    ['server-muted', { isServerMuted: true }],
  ])('says nothing when the user is %s', async (_name, state) => {
    await joined(state);
    drop();
    await wait();
    expectUntouched();
  });

  it('says nothing in push-to-talk', async () => {
    settings('push_to_talk');
    await joined();
    drop();
    await wait();
    expectUntouched();
  });

  it('says nothing when the grant has no microphone any more', async () => {
    await joined();
    drop();
    Object.assign(mockRoomInstance.localParticipant, {
      permissions: { canPublish: true, canPublishSources: [1] },
    });
    await wait();
    expectUntouched();
  });

  it('says nothing after leaving', async () => {
    const deps = await joined();
    drop();
    await leaveVoiceChannel(deps);
    await wait();
    expectUntouched();
  });

  it('says nothing after moving to another call', async () => {
    const deps = await joined();
    drop();
    deps.setRoom({ ...mockRoomInstance } as unknown as Room);
    await wait();
    expectUntouched();
  });

  it('says nothing while the room is not connected', async () => {
    const deps = await joined();
    drop();
    (deps.getRoom() as unknown as { state: string }).state = 'reconnecting';
    await wait();
    expectUntouched();
  });

  it('starts the wait over on a second drop', async () => {
    await joined();
    drop();
    await wait(MIC_RESTORE_WAIT_MS - 1_000);
    drop(false);
    await wait(MIC_RESTORE_WAIT_MS - 1);
    expect(isMicTurnedOff()).toBe(false);
    await wait(1);
    expect(isMicTurnedOff()).toBe(true);
  });

  it('ends the wait on a press after a second drop', async () => {
    const deps = await joined();
    drop();
    await wait(1_000);
    drop(false);
    await toggleDeafenUnified(deps);
    await wait();
    expect(isMicTurnedOff()).toBe(false);
  });

  it('keeps the notice when another drop follows it', async () => {
    await joined();
    drop();
    await wait();
    drop(false);
    await wait();
    expect(isMicTurnedOff()).toBe(true);
  });

  it.each([
    ['leaving', (deps: Deps) => leaveVoiceChannel(deps)],
    ['the call ending', (deps: Deps) => endVoiceSession(VoiceEndReason.ParticipantRemoved, deps)],
    ['joining another call', async () => joinVoiceChannel({ ...channelParams, channelId: 'ch-2' }, createMockDeps())],
  ])('takes the notice away on %s', async (_name, end) => {
    const deps = await joined();
    drop();
    await wait();
    await end(deps);
    expect(isMicTurnedOff()).toBe(false);
  });

  it('keeps the notice through an automatic rejoin', async () => {
    const deps = await joined();
    drop();
    await wait();
    await joinVoiceChannel({ ...channelParams, quiet: true, startMuted: true }, deps);
    expect(isMicTurnedOff()).toBe(true);
  });

  describe('two microphone publications', () => {
    const pub = () => ({ source: 'microphone', track: {}, isMuted: false, mute: vi.fn().mockResolvedValue(undefined) });

    function publishTwo() {
      const [first, second] = [pub(), pub()];
      mockLocalParticipant.trackPublications.set('a', first).set('c', { source: 'camera', track: {} }).set('b', second);
      roomEventHandlers.localTrackPublished();
      return { first, second };
    }

    it('unpublishes the extra one and leaves a live mic live', async () => {
      await joined();
      const { first, second } = publishTwo();
      expect(mockLocalParticipant.unpublishTrack).toHaveBeenCalledTimes(1);
      expect(mockLocalParticipant.unpublishTrack.mock.calls[0]).toEqual([second.track, true]);
      expect(mockLocalParticipant.unpublishTrack.mock.calls[0][0]).not.toBe(first.track);
      expect(first.mute).not.toHaveBeenCalled();
    });

    it.each([
      ['server-muted', { isServerMuted: true }],
      ['deafened', { isDeafened: true }],
    ])('mutes the one it keeps when %s', async (_name, state) => {
      await joined(state);
      expect(publishTwo().first.mute).toHaveBeenCalled();
    });

    it('mutes the one it keeps when the user last muted', async () => {
      const deps = await joined();
      mockLocalParticipant.isMicrophoneEnabled = true;
      await toggleMicrophone(deps);
      expect(publishTwo().first.mute).toHaveBeenCalled();
    });

    it('mutes the one it keeps when deafened after an earlier unmute', async () => {
      const deps = await joined();
      mockLocalParticipant.isMicrophoneEnabled = false;
      await toggleMicrophone(deps);
      await toggleDeafenUnified(deps);
      const state = deps.getVoiceState();
      deps.getVoiceState = () => ({ ...state, isDeafened: true });
      expect(publishTwo().first.mute).toHaveBeenCalled();
    });

    it('does nothing with a single publication', async () => {
      await joined({ isServerMuted: true });
      const only = pub();
      mockLocalParticipant.trackPublications.set('a', only);
      roomEventHandlers.localTrackPublished();
      expect(mockLocalParticipant.unpublishTrack).not.toHaveBeenCalled();
      expect(only.mute).not.toHaveBeenCalled();
    });
  });
});

describe('soundboard presses (#1309)', () => {
  const params = {
    channelId: 'ch-1',
    channelName: 'General',
    communityId: 'c1',
    isPrivate: false,
    createdAt: '2025-01-01',
    user: { id: 'user-1', username: 'testuser' },
    connectionInfo: { url: 'ws://localhost:7880' },
  };
  const press = { id: 'sound-1', fileId: 'file-1' };
  const answer = (carrier: 'event' | 'track') => ({ data: { playId: 'play-1', userId: 'user-1', carrier } });

  async function joined() {
    vi.mocked(livekitControllerGenerateToken).mockResolvedValueOnce({ data: { token: 't' } } as never);
    const deps = createMockDeps();
    await joinVoiceChannel(params, deps);
    return deps;
  }

  beforeEach(() => {
    vi.clearAllMocks();
    soundboard.played.mockResolvedValue('played');
    soundboard.trackPlay.mockResolvedValue({ ended: Promise.resolve() });
    soundboard.fetch.mockImplementation(() => Promise.resolve(new Response(new ArrayBuffer(4))));
    vi.mocked(soundboardControllerPlaySound).mockResolvedValue(answer('event') as never);
  });

  it('asks for sound events with the token', async () => {
    await joined();
    expect(vi.mocked(livekitControllerGenerateToken).mock.calls[0][0]?.body).toMatchObject({ soundEvents: true });
  });

  it("POSTs and plays what the answer says; `event` publishes no track", async () => {
    const deps = await joined();
    await playSoundboard(press, deps);
    expect(soundboardControllerPlaySound).toHaveBeenCalledWith(
      expect.objectContaining({ path: { channelId: 'ch-1' }, body: expect.objectContaining({ soundId: 'sound-1' }) }),
    );
    expect(soundboard.played).toHaveBeenCalledTimes(1);
    expect(soundboard.played).toHaveBeenCalledWith(expect.objectContaining({ playId: 'play-1' }), { own: true });
    expect(soundboard.trackPlay).not.toHaveBeenCalled();
  });

  it('carrier `track`: publishes the track', async () => {
    const deps = await joined();
    vi.mocked(soundboardControllerPlaySound).mockResolvedValue(answer('track') as never);
    await playSoundboard(press, deps);
    expect(soundboard.trackPlay).toHaveBeenCalledTimes(1);
    expect(soundboard.played).toHaveBeenCalledWith(expect.anything(), expect.objectContaining({ own: true }));
  });

  it('429 disables for retryAfterMs, plays nothing and does not retry', async () => {
    const deps = await joined();
    vi.mocked(soundboardControllerPlaySound).mockRejectedValue({ statusCode: 429, retryAfterMs: 700 });
    await playSoundboard(press, deps);
    expect(soundboard.setCooldown).toHaveBeenCalledWith(700);
    expect(soundboardControllerPlaySound).toHaveBeenCalledTimes(1);
    expect(soundboard.played).not.toHaveBeenCalled();
    expect(soundboard.trackPlay).not.toHaveBeenCalled();
    expect(deps.showNotification).not.toHaveBeenCalled();
  });

  it('tells the sender about a refused press', async () => {
    const deps = await joined();
    vi.mocked(soundboardControllerPlaySound).mockRejectedValue({ statusCode: 409, message: 'You are not in this call' });
    await playSoundboard(press, deps);
    expect(deps.showNotification).toHaveBeenCalledWith('You are not in this call', 'error');
  });

  it('leaving while the server answers plays nothing', async () => {
    const deps = await joined();
    vi.mocked(soundboardControllerPlaySound).mockImplementation((async () => {
      await leaveVoiceChannel(deps);
      return answer('event');
    }) as never);
    await playSoundboard(press, deps);
    expect(soundboard.played).not.toHaveBeenCalled();
    expect(soundboard.stopAll).toHaveBeenCalled();
    expect(soundboard.dispose).toHaveBeenCalled();
  });

  it('a deafened user presses nothing', async () => {
    const deps = await joined();
    const state = deps.getVoiceState();
    await playSoundboard(press, { ...deps, getVoiceState: () => ({ ...state, isDeafened: true }) });
    expect(soundboardControllerPlaySound).not.toHaveBeenCalled();
  });

  it('Stop stops here and asks the server to stop it for everyone', async () => {
    const deps = await joined();
    soundboard.getSnapshot.mockReturnValue({ own: { playId: 'play-1', channelId: 'ch-1', soundId: 'sound-1' } });
    const tokens = await import('../../utils/tokenService');
    tokens.setAccessToken(`h.${btoa(JSON.stringify({ sub: 'user-1' }))}.s`);
    await stopSoundboard(deps);
    tokens.clearTokens();
    expect(soundboard.stopUser).toHaveBeenCalledWith('user-1');
    expect(soundboardControllerStopSound).toHaveBeenCalledWith(
      expect.objectContaining({ path: { channelId: 'ch-1' }, body: { playId: 'play-1' } }),
    );
  });

  it('a press while the mic is still opening on a new server POSTs, it publishes no track', async () => {
    vi.mocked(livekitControllerGenerateToken).mockResolvedValueOnce({ data: { token: 't', soundEvents: true } } as never);
    let openMic: () => void = () => undefined;
    mockLocalParticipant.setMicrophoneEnabled.mockReturnValueOnce(new Promise<undefined>((resolve) => (openMic = () => resolve(undefined))));
    const deps = createMockDeps();
    let room: unknown = null;
    deps.setRoom = vi.fn((next) => { room = next; });
    deps.getRoom = () => room as never;
    const join = joinVoiceChannel(params, deps);
    await vi.waitFor(() => expect(mockLocalParticipant.setMicrophoneEnabled).toHaveBeenCalled());
    const state = deps.getVoiceState();
    await playSoundboard(press, { ...deps, getVoiceState: () => ({ ...state, currentChannelId: 'ch-1' }) });
    expect(soundboardControllerPlaySound).toHaveBeenCalledTimes(1);
    expect(soundboard.trackPlay).not.toHaveBeenCalled();
    openMic();
    await join;
  });

  it.each([
    ['granted', {}, { canPublish: true }, true],
    ['server muted', { isServerMuted: true }, { canPublish: true }, false],
    ['not granted', {}, { canPublish: false }, false],
  ])('says whether you can send a track: %s', async (_name, extra, permissions, expected) => {
    const deps = await joined();
    Object.assign(mockLocalParticipant, { permissions });
    const state = { ...deps.getVoiceState(), ...extra };
    await playSoundboard(press, { ...deps, getVoiceState: () => state });
    delete (mockLocalParticipant as { permissions?: unknown }).permissions;
    expect(vi.mocked(soundboardControllerPlaySound).mock.calls[0][0].body).toMatchObject({ canSendTrack: expected });
  });

  it("a track play is heard locally at your soundboard volume", async () => {
    const deps = await joined();
    vi.mocked(soundboardControllerPlaySound).mockResolvedValue(answer('track') as never);
    vi.mocked(getCachedItem).mockImplementation(() => ({ soundboardVolume: 40 }) as never);
    await playSoundboard(press, deps);
    vi.mocked(getCachedItem).mockReset();
    expect(soundboard.trackPlay.mock.calls[0][3]).toEqual({ monitorGain: 0.4 });
  });

  it('stopping a track play stops the track, also one still on its way', async () => {
    const deps = await joined();
    vi.mocked(soundboardControllerPlaySound).mockResolvedValue(answer('track') as never);
    soundboard.fetch.mockImplementationOnce(() => {
      soundboard.played.mock.calls[0][1].track.stop();
      return Promise.resolve(new Response(new ArrayBuffer(4)));
    });
    await playSoundboard(press, deps);
    expect(soundboard.trackPlay).not.toHaveBeenCalled();
    await vi.waitFor(() => expect(soundboard.trackStop).toHaveBeenCalled());
  });

  const notInCall = { statusCode: 409, errorCode: 'SOUNDBOARD_NOT_IN_CALL', message: 'You are not in this call' };

  it('an expired presence is refreshed and the press retried, once', async () => {
    const deps = await joined();
    vi.mocked(soundboardControllerPlaySound).mockRejectedValueOnce(notInCall);
    await playSoundboard(press, deps);
    expect(voicePresenceControllerRefreshPresence).toHaveBeenCalledWith(expect.objectContaining({ path: { channelId: 'ch-1' } }));
    expect(soundboard.played).toHaveBeenCalledTimes(1);
    expect(deps.showNotification).not.toHaveBeenCalled();

    vi.mocked(soundboardControllerPlaySound).mockClear().mockRejectedValue(notInCall);
    await playSoundboard(press, deps);
    expect(soundboardControllerPlaySound).toHaveBeenCalledTimes(2);
    expect(deps.showNotification).toHaveBeenCalledWith('You are not in this call', 'error');
  });

  it.each([
    ['409', notInCall],
    ['429', { statusCode: 429, retryAfterMs: 9_000 }],
  ])('a %s that arrives after you left does nothing', async (_status, refusal) => {
    const deps = await joined();
    vi.mocked(soundboardControllerPlaySound).mockImplementation((async () => {
      await leaveVoiceChannel(deps);
      throw refusal;
    }) as never);
    await playSoundboard(press, deps);
    expect(deps.showNotification).not.toHaveBeenCalled();
    expect(soundboard.setCooldown).not.toHaveBeenCalled();
    expect(voicePresenceControllerRefreshPresence).not.toHaveBeenCalled();
    expect(soundboardControllerPlaySound).toHaveBeenCalledTimes(1);
  });
});
