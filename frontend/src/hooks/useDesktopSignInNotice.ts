import { ServerEvents } from '@semaphore-chat/shared';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { showDesktopSignInNotice } from '../data/signInNotice';

/**
 * Tells this session when another device signs in to the account, so a
 * sign-in the user didn't make doesn't go unnoticed.
 * The shell shows it as a banner that stays until dismissed (data/signInNotice.ts).
 */
export const useDesktopSignInNotice = () => {
  useServerEvent(ServerEvents.DESKTOP_SIGN_IN, showDesktopSignInNotice);
};
