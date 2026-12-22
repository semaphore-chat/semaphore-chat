/**
 * The call bar under a `bare` screen (profile, communities, create community, not found): while a call runs (or there
 * is a voice notice), Mute, Deafen and Leave stay on screen. The islands templates have their own call slot.
 */
import type { JSX } from 'react';
import { CallFooter } from '../../../kit';
import { useCallSlotShown } from '../../../data/callSlot';
import { ShellCall } from '../pieces/call/ShellCall';

/** Reads the voice state, which changes often: only this re-renders for it, not the screen. */
export function BareCallSlot(): JSX.Element | null {
  return useCallSlotShown() ? (
    <CallFooter>
      <ShellCall />
    </CallFooter>
  ) : null;
}
