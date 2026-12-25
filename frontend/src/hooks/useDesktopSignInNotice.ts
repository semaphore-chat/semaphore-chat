import { ServerEvents } from '@semaphore-chat/shared';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { showDesktopSignInNotice } from '../data/signInNotice';

/**
 * Tells this session when a desktop app signs in to the account through a
 * browser approval, so an approval the user didn't make doesn't go unnoticed.
 * The shell shows it as a banner that stays until dismissed (data/signInNotice.ts).
 */
export const useDesktopSignInNotice = () => {
  useServerEvent(ServerEvents.DESKTOP_SIGN_IN, showDesktopSignInNotice);
};
