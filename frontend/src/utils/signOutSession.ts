import type { QueryClient } from "@tanstack/react-query";
import type { NavigateFunction } from "react-router-dom";
import { disconnectSocket } from "./socketSingleton";
import { cancelPendingJoin, clearSavedConnection } from "../features/voice/voiceActions";
import { cancelVoiceReconnect } from "../features/voice/reconnectControl";
import { releasePushSubscription } from "./pushSession";
import { releaseAllAttachmentSends } from "./attachmentSend";
import { listPendingUploads } from "./pendingUploadStore";
import { isPushSupported } from "./pushSubscription";
import {
  clearServerSignOutOwed,
  getAccessTokenUserId,
  getElectronRefreshToken,
  markServerSignOutOwed,
} from "./tokenService";
import { isElectron } from "./platform";
import { endLocalSession } from "./endLocalSession";
import { requestServerLogout } from "./serverSignOut";
import type { LoginLocationState } from "../data/auth";

export interface SignOutSessionOptions {
  queryClient: QueryClient;
  voiceConnected: boolean;
  leaveVoice: () => Promise<unknown>;
  navigate: NavigateFunction;
  /** Router state for the login page (e.g. where to return to after signing in as someone else) */
  loginState?: LoginLocationState;
}

let inProgress: Promise<void> | null = null;
const listeners = new Set<() => void>();

function setInProgress(value: Promise<void> | null) {
  inProgress = value;
  listeners.forEach((listener) => listener());
}

/** Whether a user-initiated sign-out is running. */
export function isSigningOut(): boolean {
  return inProgress !== null;
}

/** Subscribe to isSigningOut() changes (for useSyncExternalStore). */
export function subscribeSigningOut(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

async function run({
  queryClient,
  voiceConnected,
  leaveVoice,
  navigate,
  loginState,
}: SignOutSessionOptions): Promise<void> {
  // Who is leaving, before anything can clear or replace the token
  const userId = getAccessTokenUserId();
  if (voiceConnected) {
    try {
      await leaveVoice();
    } catch {
      // Best effort — don't block logout
    }
  }
  // Needs the session, like the push removal below
  // (Not awaited with nothing to release: sign-out then goes straight on.)
  if (listPendingUploads().length > 0) await releaseAllAttachmentSends();
  // A join still connecting must not complete while the logout call runs
  cancelVoiceReconnect();
  cancelPendingJoin();
  // Before the logout call: no rejoin and no socket events (the server's
  // SESSION_TERMINATED for this very logout) while it runs
  clearSavedConnection();
  disconnectSocket();
  // Owed from here until confirmed: closing the tab now must not leave the
  // session to sign back in. It also stops refreshes, so if the access token
  // has expired the push removal below is lost (the logout itself gets a token
  // of its own, see requestServerLogout).
  if (!isElectron()) markServerSignOutOwed();
  // Needs the session, so before the logout call
  if (isPushSupported()) await releasePushSubscription({ tellServer: true, userId });
  let confirmed = false;
  try {
    // Electron clients must send refresh token in body since cookies don't work cross-origin
    const refreshToken = isElectron() ? (await getElectronRefreshToken()) ?? undefined : undefined;
    confirmed = await requestServerLogout(refreshToken);
  } catch {
    // Reading the Electron refresh token failed: nothing was sent
  } finally {
    // On the web only the server can delete the httpOnly refresh cookie:
    // until it confirms, the cookie must not sign anyone back in. (Electron
    // deletes its stored refresh token in clearTokens.)
    // (Marked again: a refresh already under way may have cleared it.)
    if (confirmed) clearServerSignOutOwed();
    else if (!isElectron()) markServerSignOutOwed();
    endLocalSession(queryClient, { signedOut: true, userId });
    if (loginState) navigate("/login", { state: loginState });
    else navigate("/login");
  }
}

/**
 * The one user-initiated sign-out sequence (useLogout, behind every sign-out
 * control): leave voice (best effort), cancel a join still connecting, forget
 * the saved voice connection, drop the socket and the push subscription, call the logout endpoint (at most LOGOUT_REQUEST_TIMEOUT_MS,
 * with the Electron refresh token in the body), then always run the shared
 * local teardown (endLocalSession) and navigate to /login. Local sign-out
 * completes promptly even if the server can't be reached; on the web the
 * server sign-out is then owed (see serverSignOut.ts).
 *
 * A call while one is running returns the running one: a second click does
 * nothing.
 */
export function signOutSession(options: SignOutSessionOptions): Promise<void> {
  if (inProgress) return inProgress;
  const promise = run(options).finally(() => setInProgress(null));
  setInProgress(promise);
  return promise;
}
