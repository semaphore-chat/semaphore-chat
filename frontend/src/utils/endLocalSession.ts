import type { QueryClient } from "@tanstack/react-query";
import { cancelPendingJoin, clearSavedConnection } from "../features/voice/voiceActions";
import { cancelVoiceReconnect } from "../features/voice/reconnectControl";
import { releasePushSubscription } from "./pushSession";
import { disconnectSocket } from "./socketSingleton";
import { clearTokens, getAccessTokenUserId } from "./tokenService";
import { clearComposerDrafts, endComposerDraftSession } from "../hooks/useComposerDraft";
import { clearShellSessionState } from "../shell/sessionState";
import { clearSessionCaches } from "./clearSessionCaches";

/**
 * The local teardown that ends a session on this tab: the one function every
 * session-ending path calls (a manual sign-out after its server logout call;
 * AuthGate when the server ended the session, refused it on load, or the
 * user chose "Sign in again"), so no path can skip a step. In order:
 *
 * 1. cancel a voice join or rejoin still under way, and forget the saved
 *    voice connection (no rejoin into this account's call),
 * 2. disconnect the socket,
 * 3. clear the tokens (and mark the session ended, see hasSessionEnded),
 * 4. on a sign-out the user asked for, drop the composer drafts; otherwise keep
 *    them for the same user signing in again (see claimComposerDrafts),
 * 5. forget the new design's state of this session (clearShellSessionState):
 *    this tab's design preview, this browser's copy of the account's "new
 *    design" setting (storage, cached query, ThemeProvider value), a desktop
 *    sign-in notice still showing, the connection history and which banners
 *    were read out,
 * 6. clear the query cache and abort pending uploads,
 * 7. drop this browser's push subscription, unless it is another user's by now
 *    (not waited for).
 *
 * Idempotent. Navigation to the login page is the caller's.
 */
export function endLocalSession(
  queryClient: QueryClient,
  {
    signedOut = false,
    userId = getAccessTokenUserId(),
  }: { signedOut?: boolean; userId?: string | null } = {},
): void {
  cancelVoiceReconnect();
  cancelPendingJoin();
  clearSavedConnection();
  disconnectSocket();
  clearTokens();
  if (signedOut) clearComposerDrafts();
  else endComposerDraftSession();
  clearShellSessionState(queryClient);
  clearSessionCaches(queryClient);
  void releasePushSubscription({ userId });
}
