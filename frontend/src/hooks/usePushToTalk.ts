import { useEffect, useState, useCallback, useRef, useSyncExternalStore } from 'react';
import { useVoice, useVoiceDispatch } from '../contexts/VoiceContext';
import { useRoom } from './useRoom';
import { useVoiceSettings } from './useVoiceSettings';
import { pushToTalkStore } from '../features/voice/pushToTalkStore';
import { logger } from '../utils/logger';

/**
 * The Push to Talk engine.
 *
 * When PTT mode is active and user is connected to voice,
 * this hook listens for the configured PTT key and controls
 * the microphone accordingly.
 *
 * Mount it exactly once per call: `VoiceSessionEffects` does, above every
 * shell, so the key keeps working on any screen. It publishes the held state
 * and its press/release to `pushToTalkStore`; UI reads them through
 * `usePushToTalkStatus()` instead of mounting a second engine.
 *
 * @param options.canSpeak - false (no SPEAK in this channel, or timed out)
 *   ignores presses: the server would refuse the microphone anyway.
 * @returns Object with PTT state information
 */
export function usePushToTalk(options: { canSpeak?: boolean } = {}) {
  const canSpeak = options.canSpeak ?? true;
  const { getRoom } = useRoom();
  const voiceState = useVoice();
  const { stateRef } = useVoiceDispatch();
  const { inputMode, pushToTalkKey, pushToTalkKeyDisplay, isPushToTalk } = useVoiceSettings();

  const [isKeyHeld, setIsKeyHeld] = useState(false);
  const isKeyHeldRef = useRef(false);
  // Ref so the shared press handler always sees the current permission
  const canSpeakRef = useRef(canSpeak);
  useEffect(() => {
    canSpeakRef.current = canSpeak;
  }, [canSpeak]);
  // Ref so release knows whether push-to-talk is still the active mode.
  const isPushToTalkRef = useRef(isPushToTalk);
  isPushToTalkRef.current = isPushToTalk;

  // Track if PTT is active (connected to voice AND in PTT mode)
  const isActive = voiceState.isConnected && isPushToTalk;

  // Core "start transmitting" logic, shared by the keyboard handler and the
  // programmatic (touch hold-to-talk) path. Keeping a single implementation
  // means both routes honor the same guards — notably the server-mute check
  // read via stateRef (#380) so we always see the CURRENT value, never a
  // stale closure.
  // Resolves true when this press started a hold (the caller then owns its
  // release), false when it was ignored.
  const pttPress = useCallback(async (): Promise<boolean> => {
    // Only meaningful while connected and in PTT mode, and ignore re-entrant
    // presses while already held (the keyboard path filters these via
    // event.repeat; programmatic callers get the same protection here).
    if (!isActive) return false;
    if (isKeyHeldRef.current) return false;

    if (!canSpeakRef.current) {
      logger.dev('[PTT] Press without SPEAK permission, ignoring');
      return false;
    }

    const room = getRoom();
    if (!room) return false;

    // Block transmit when server-muted (as toggleMicrophone does) or deafened
    // (deafen mutes the mic, and in PTT mode the key is the only unmute; the
    // native client's key is dead while deafened too).
    const mayNotTransmit = () => stateRef.current.isServerMuted || stateRef.current.isDeafened;
    if (mayNotTransmit()) {
      logger.dev('[PTT] Press while server muted or deafened, ignoring');
      return false;
    }

    try {
      isKeyHeldRef.current = true;
      setIsKeyHeld(true);
      await room.localParticipant.setMicrophoneEnabled(true);
      logger.dev('[PTT] Pressed, microphone enabled');
      // Deafened or server-muted while the mic was opening: close it again.
      if (mayNotTransmit()) {
        await room.localParticipant.setMicrophoneEnabled(false);
      }
    } catch (error) {
      logger.error('[PTT] Failed to enable microphone:', error);
    }
    return true;
  }, [isActive, getRoom, stateRef]);

  // Core "stop transmitting" logic, shared by keyboard keyup, window blur, and
  // the programmatic (touch) release path.
  const pttRelease = useCallback(async () => {
    isKeyHeldRef.current = false;
    setIsKeyHeld(false);
    // A hold that began in push-to-talk may be released after switching to
    // voice activity: the mic now belongs to voice activity and must be left
    // as the user (or the server) has it.
    if (!isPushToTalkRef.current) {
      logger.dev('[PTT] Released after switching to voice activity; microphone left as is');
      return;
    }
    const room = getRoom();
    if (!room) return;

    try {
      await room.localParticipant.setMicrophoneEnabled(false);
      logger.dev('[PTT] Released, microphone disabled');
    } catch (error) {
      logger.error('[PTT] Failed to disable microphone:', error);
    }
  }, [getRoom]);

  // Handle keydown - enable microphone
  const handleKeyDown = useCallback((event: KeyboardEvent) => {
    // Check if this is our PTT key
    if (event.code !== pushToTalkKey) return;

    // Ignore if key is being held (repeat events)
    if (event.repeat) return;

    // Don't activate PTT if user is typing in an input field
    const target = event.target as HTMLElement;
    if (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable) {
      return;
    }

    event.preventDefault();
    void pttPress();
  }, [pushToTalkKey, pttPress]);

  // Handle keyup - disable microphone
  const handleKeyUp = useCallback((event: KeyboardEvent) => {
    // Check if this is our PTT key
    if (event.code !== pushToTalkKey) return;
    void pttRelease();
  }, [pushToTalkKey, pttRelease]);

  // Handle window blur - release mic if user switches tabs while holding key
  const handleBlur = useCallback(() => {
    if (!isKeyHeldRef.current) return;
    void pttRelease();
  }, [pttRelease]);

  // Set up event listeners when PTT is active
  useEffect(() => {
    if (!isActive) {
      // Reset state when PTT becomes inactive
      if (isKeyHeldRef.current) {
        isKeyHeldRef.current = false;
        setIsKeyHeld(false);
      }
      return;
    }

    logger.dev('[PTT] Push to Talk activated, listening for key:', pushToTalkKey);

    window.addEventListener('keydown', handleKeyDown);
    window.addEventListener('keyup', handleKeyUp);
    window.addEventListener('blur', handleBlur);

    return () => {
      window.removeEventListener('keydown', handleKeyDown);
      window.removeEventListener('keyup', handleKeyUp);
      window.removeEventListener('blur', handleBlur);

      // Ensure mic is disabled when hook unmounts while key is held. A
      // switch to voice activity also ends this effect: only mute on unmount
      // if push-to-talk is still the active mode.
      if (isKeyHeldRef.current && isPushToTalkRef.current) {
        const room = getRoom();
        if (room) {
          room.localParticipant.setMicrophoneEnabled(false);
        }
      }
    };
  }, [isActive, pushToTalkKey, handleKeyDown, handleKeyUp, handleBlur, getRoom]);

  // Apply the correct mic state when the input mode changes mid-call (#381).
  //
  // PTT -> voice activity: in PTT mode the resting state of the mic
  // publication is always muted (keyup/blur mute it), and the mute state is
  // one-dimensional — there is no separate "user clicked mute" flag, so a
  // manual mute while in PTT mode is indistinguishable from the PTT-idle
  // mute. The pragmatic rule: unmute so voice activity transmits immediately
  // (that is what choosing VA means). A user who is server-muted, deafened or
  // without SPEAK gets the mic turned off instead: they may have switched while
  // holding the talk key, whose release no longer mutes.
  //
  // Voice activity -> PTT: the resting state must be muted until the PTT key
  // is held. The activation effect above only attaches listeners and never
  // mutes, so handle it on the transition.
  const prevIsPushToTalkRef = useRef(isPushToTalk);
  useEffect(() => {
    const wasPushToTalk = prevIsPushToTalkRef.current;
    prevIsPushToTalkRef.current = isPushToTalk;

    if (wasPushToTalk === isPushToTalk) return;
    if (!voiceState.isConnected) return;

    const room = getRoom();
    if (!room) return;

    if (isPushToTalk) {
      // VA -> PTT: rest muted until the key is held
      room.localParticipant.setMicrophoneEnabled(false)
        .then(() => logger.dev('[PTT] Switched to push to talk, microphone muted until key held'))
        .catch((error) => logger.error('[PTT] Failed to mute microphone on mode switch:', error));
    } else {
      // PTT -> VA: open the mic only if the user may speak (see comment above)
      const open = canSpeak && !voiceState.isServerMuted && !voiceState.isDeafened;
      room.localParticipant.setMicrophoneEnabled(open)
        .then(() => logger.dev('[PTT] Switched to voice activity, microphone enabled:', open))
        .catch((error) => logger.error('[PTT] Failed to set microphone on mode switch:', error));
    }
  }, [isPushToTalk, canSpeak, voiceState.isConnected, voiceState.isServerMuted, voiceState.isDeafened, getRoom]);

  // Share the held state and the transmit controls with the UI.
  useEffect(() => {
    pushToTalkStore.setKeyHeld(isKeyHeld);
  }, [isKeyHeld]);
  useEffect(() => () => pushToTalkStore.setKeyHeld(false), []);
  useEffect(
    () => pushToTalkStore.setControls({ press: pttPress, release: pttRelease }),
    [pttPress, pttRelease],
  );

  return {
    // Whether PTT mode is currently active (connected + PTT mode enabled)
    isActive,

    // Whether the PTT key is currently being held
    isKeyHeld,

    // The display name of the current PTT key
    currentKeyDisplay: pushToTalkKeyDisplay,

    // Current input mode
    inputMode,

    // Programmatic transmit controls, sharing the exact guards/state the
    // keyboard path uses. Used by touch "hold-to-talk" UI.
    pttPress,
    pttRelease,
  };
}

/**
 * Push to Talk as the UI shows it: whether PTT is on for this call, whether
 * the key is held, the key's name, and press/release for touch hold-to-talk.
 * Reads the engine's state (see `usePushToTalk`); mounts no key listener.
 */
export function usePushToTalkStatus() {
  const voiceState = useVoice();
  const { inputMode, pushToTalkKeyDisplay, isPushToTalk } = useVoiceSettings();
  const { isKeyHeld } = useSyncExternalStore(pushToTalkStore.subscribe, pushToTalkStore.getSnapshot);

  // A hold this reader started and has not released. The engine outlives the
  // UI, so if this reader unmounts mid-hold (a touch hold-to-talk while the
  // layout changes: the pointer-captured button leaves the DOM and its
  // pointerup never arrives) it must end the hold itself, or the mic stays
  // live with no finger on the button.
  const holdingRef = useRef(false);
  const pttPress = useCallback(async () => {
    holdingRef.current = true;
    const started = await pushToTalkStore.press();
    // Released (or unmounted) meanwhile: nothing left to own.
    if (!started) holdingRef.current = false;
  }, []);
  const pttRelease = useCallback(async () => {
    holdingRef.current = false;
    await pushToTalkStore.release();
  }, []);
  useEffect(
    () => () => {
      if (!holdingRef.current) return;
      holdingRef.current = false;
      void pushToTalkStore.release();
    },
    [],
  );

  return {
    isActive: voiceState.isConnected && isPushToTalk,
    isKeyHeld,
    currentKeyDisplay: pushToTalkKeyDisplay,
    inputMode,
    pttPress,
    pttRelease,
  };
}
