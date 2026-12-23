/**
 * Domain events for the life of a DM voice call, emitted by VoicePresence
 * and handled by the push side (DmCallPushService) so a closed app is rung.
 *
 * Emitted fire-and-forget with `EventEmitter2.emit`; listeners handle their
 * own errors (a push failure must never fail the presence operation).
 */
export const DM_CALL_STARTED = 'dm.call.started';
export const DM_CALL_ANSWERED = 'dm.call.answered';
export const DM_CALL_DECLINED = 'dm.call.declined';
export const DM_CALL_ENDED = 'dm.call.ended';

/** The first participant joined an empty DM call. */
export interface DmCallStartedEvent {
  dmGroupId: string;
  /** Per-call id, also kept in Redis while the call can still be declined. */
  callId: string;
  startedAt: number;
  starter: {
    id: string;
    username: string;
    displayName: string | null;
  };
  /**
   * The call this one replaces, when it never ended cleanly. No DM_CALL_ENDED
   * goes out for it: whoever isn't rung again must be told it ended.
   */
  replaced?: { startedAt?: number };
}

/** A member other than the starter joined a running DM call. */
export interface DmCallAnsweredEvent {
  dmGroupId: string;
  userId: string;
  /** The call's `startedAt`, when still known. */
  startedAt?: number;
}

/** A member declined the ringing DM call (first decline only). */
export interface DmCallDeclinedEvent {
  dmGroupId: string;
  userId: string;
  /** The call's `startedAt`, when still known. */
  startedAt?: number;
}

/** The last participant left the DM call. */
export interface DmCallEndedEvent {
  dmGroupId: string;
  /** The call's `startedAt`, when still known. */
  startedAt?: number;
}
