/**
 * Whether the user means the mic of the current call to be off.
 *
 * LiveKit clears a room's publications before it reports the disconnect, so a
 * dead room always looks muted and can't say what the user wanted. This does:
 * it is set by each join and by the live room's mute events, and by a mute,
 * unmute or deafen pressed while there is no working mic (reconnecting).
 */
let muted = false;
/** Pressed since the last join started: it wins over what that join was asked for. */
let choice: boolean | null = null;
const listeners = new Set<() => void>();

export const isCallMicMuted = (): boolean => muted;

export function setCallMicMuted(value: boolean): void {
  muted = value;
  listeners.forEach((listener) => listener());
}

export function chooseCallMicMuted(value: boolean): void {
  choice = value;
  setCallMicMuted(value);
}

export function resetCallMicChoice(): void {
  choice = null;
}

export const getCallMicChoice = (): boolean | null => choice;

export function subscribeCallMic(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
