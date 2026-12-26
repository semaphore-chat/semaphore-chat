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

/**
 * What the person last chose for a room's mic (a join, a mute or unmute, deafen). False means they want it off:
 * a mic LiveKit turned off by itself is not one of those.
 */
const intents = new WeakMap<object, boolean>();

export function noteMicIntent(room: object, enabled: boolean): void {
  intents.set(room, enabled);
}

export const getMicIntent = (room: object): boolean | undefined => intents.get(room);

export function resetCallMicChoice(): void {
  choice = null;
}

export const getCallMicChoice = (): boolean | null => choice;

export const MIC_TURNED_OFF_MESSAGE =
  'Your microphone turned off while reconnecting. Press the mic button to turn it back on.';

/** A reconnect left the mic off and the user has not been told otherwise yet (the call bar's notice). */
let turnedOff = false;

export const isMicTurnedOff = (): boolean => turnedOff;

export function setMicTurnedOff(value: boolean): void {
  turnedOff = value;
  listeners.forEach((listener) => listener());
}

export function subscribeCallMic(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
