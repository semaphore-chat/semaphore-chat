/**
 * The shell's per-session state in this browser, forgotten when a session ends (review I5).
 *
 * The shared session teardown (`utils/endLocalSession.ts`) calls it, so every path that ends a session
 * on this tab clears it: a sign-out, the server ending it mid-session, "Sign in again", and a page-load
 * refresh refused while a token was held. Two paths end a session without that teardown and call it
 * themselves: a page load with no token whose refresh is refused (keeping a `?design=lounge` link opened now),
 * and the switch to another server in Settings (which clears the tokens and reloads).
 */
import { dismissDesktopSignInNotice } from '../data/signInNotice';
import { forgetConnectionHistory } from '../data/connection';
import { setNativeMoveDialogOpen } from '../data/nativeMoveDialog';
import { closeFixtures } from './fixtureAccess';
import { forgetAllAnnouncements } from './bannerMemory';
import { forgetRouteMemory } from './routeMemory';
import { forgetLastCommunity } from '../utils/lastCommunity';
import { forgetVoiceChannels } from './voiceChannelMemory';
import { forgetSettingsReturn } from './settingsReturn';

export interface ClearShellSessionStateOptions {
  /**
   * Keep this tab's test fixtures open: a page load that finds no session must not drop a `?design=lounge` link
   * opened before signing in (it is meant to survive the login redirect).
   */
  keepFixtures?: boolean;
}

/**
 * Forgets this tab's test fixtures, the desktop sign-in notice, the desktop app's open dialog about the native app, the connection history,
 * which banners were read out, and the shell's route memory (the rows the user last activated: their community and
 * channel ids), the community last opened, the voice channels it has seen and where user settings were opened from.
 */
export function clearShellSessionState({ keepFixtures }: ClearShellSessionStateOptions = {}): void {
  if (!keepFixtures) closeFixtures();
  dismissDesktopSignInNotice();
  setNativeMoveDialogOpen(false);
  forgetConnectionHistory();
  forgetAllAnnouncements();
  forgetRouteMemory();
  forgetLastCommunity();
  forgetVoiceChannels();
  forgetSettingsReturn();
}
