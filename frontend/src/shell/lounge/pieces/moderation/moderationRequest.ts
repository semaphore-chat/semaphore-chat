/**
 * Opening a moderation dialog from a menu that closes as it is used. `ModerationHost` (the frame) owns the dialog; a
 * component module exports components only (Fast Refresh), so the context lives here.
 */
import { createContext, useContext } from 'react';

export type ModerationKind = 'kick' | 'timeout' | 'remove-timeout' | 'ban';

export interface ModerationRequest {
  kind: ModerationKind;
  communityId: string;
  userId: string;
  name: string;
}

export const ModerationRequestContext = createContext<((request: ModerationRequest) => void) | null>(null);

/** Null outside a `ModerationHost`: no moderation is offered there. Stable. */
export function useModerationRequest(): ((request: ModerationRequest) => void) | null {
  return useContext(ModerationRequestContext);
}
