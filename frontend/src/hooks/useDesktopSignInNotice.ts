import { ServerEvents, type DesktopSignInPayload } from '@semaphore-chat/shared';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { showDesktopSignInNotice } from '../data/signInNotice';

/**
 * Tells this session when another device signs in to the account or a sign-in
 * provider is connected to it, so one the user didn't make doesn't go unnoticed.
 * The shell shows it as a banner that stays until dismissed (data/signInNotice.ts).
 */
const show = ({ kind }: DesktopSignInPayload) => showDesktopSignInNotice(kind);

export const useDesktopSignInNotice = () => {
  useServerEvent(ServerEvents.DESKTOP_SIGN_IN, show);
};
