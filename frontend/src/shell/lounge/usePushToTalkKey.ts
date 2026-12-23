/**
 * Push-to-talk owns its key (`KeyboardEvent.code`, while connected to voice in push-to-talk mode): a press of it is
 * never a shortcut. Read by the Lounge's shortcuts and the unread bar's Escape.
 */
import { useCallback, useContext, useEffect, useRef, type RefObject } from 'react';
import { VoiceStateContext } from '../../contexts/VoiceContext';
import { useVoiceSettings } from '../../hooks/useVoiceSettings';

export interface PushToTalkKey {
  /** The key's code while push to talk applies, else null. */
  keyRef: RefObject<string | null>;
  /** Whether the key being pressed is that one (for an Escape step, which is not handed the event). */
  isPressed: () => boolean;
}

export function usePushToTalkKey(): PushToTalkKey {
  const voiceConnected = useContext(VoiceStateContext)?.isConnected ?? false;
  const { isPushToTalk, pushToTalkKey } = useVoiceSettings();
  const keyRef = useRef<string | null>(null);
  keyRef.current = voiceConnected && isPushToTalk ? pushToTalkKey : null;
  const pressedCode = useRef<string | null>(null);
  useEffect(() => {
    const note = (event: KeyboardEvent) => {
      pressedCode.current = event.code;
    };
    window.addEventListener('keydown', note, true);
    return () => window.removeEventListener('keydown', note, true);
  }, []);
  const isPressed = useCallback(() => keyRef.current !== null && pressedCode.current === keyRef.current, []);
  return { keyRef, isPressed };
}
