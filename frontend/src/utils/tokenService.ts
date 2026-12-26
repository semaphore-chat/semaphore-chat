/**
 * Centralized Token Refresh Service
 *
 * This service provides a single source of truth for token refresh operations,
 * preventing race conditions and ensuring consistent auth state across HTTP and WebSocket.
 */

import axios from "axios";
import { getApiUrl } from "../config/env";
import { logger } from "./logger";
import { nextSessionRefreshDelayMs } from "./sessionRefreshPolicy";
import { clearOwnSessionNeeded, deviceIdHeaders, isOwnSessionNeeded } from "./deviceId";
import { claimComposerDrafts } from "../hooks/useComposerDraft";
import type { SessionTerminatedReason } from "@semaphore-chat/shared";

// Event emitter for token refresh notifications
type TokenRefreshListener = (newToken: string) => void;
const refreshListeners: Set<TokenRefreshListener> = new Set();

/**
 * Why the user was signed out, when the server said so (SESSION_TERMINATED).
 * The login page explains some of them.
 */
export type SignOutReason = SessionTerminatedReason;

// Event emitter for unrecoverable auth failures (e.g. refresh token expired)
type AuthFailureListener = (reason?: SignOutReason) => void;
const authFailureListeners: Set<AuthFailureListener> = new Set();

/**
 * How a token refresh went:
 * - refreshed: a new access token
 * - rejected: the server refused the session (401/403), a sign-out is still
 *   owed to it, or this app must sign in itself first; only signing in helps
 * - unavailable: no answer about the session (network error, 5xx, 429...);
 *   trying again later may work
 */
export type RefreshResult =
  | { status: "refreshed"; token: string }
  | { status: "rejected" }
  | { status: "unavailable" };

// Listeners for "a refresh answered for another account" (see performRefresh)
type AccountChangedListener = (previousUserId: string) => void;
const accountChangedListeners: Set<AccountChangedListener> = new Set();

// Bumped by clearTokens(): a refresh started before it must not bring the
// session back
let sessionGeneration = 0;

/** Thrown when the session was cleared while its refresh was in flight. */
class SessionClearedError extends Error {}

/** Thrown when a refresh answered with another account's token. */
class AccountChangedError extends Error {}

// Mutex for preventing concurrent refresh attempts
let refreshPromise: Promise<RefreshResult> | null = null;

// The running refreshSessionWithRetry() ladder, shared by concurrent callers
let retryLadderPromise: Promise<RefreshResult> | null = null;

// Until when refreshSessionWithRetry() answers "unavailable" without asking
// the server (epoch ms), after a whole ladder of attempts failed
let refreshCooldownUntil = 0;

/**
 * After refreshSessionWithRetry() gives up, how long it answers "unavailable"
 * straight away. Protects the rate-limited /auth/refresh endpoint from every
 * failing REST call starting a new ladder while the server is down.
 */
export const REFRESH_COOLDOWN_MS = 10_000;

/**
 * Timeout for the /auth/refresh request. A hung request would otherwise hold
 * the cross-tab refresh lock (and every other tab's refresh) forever. Short
 * enough that a retry after a timeout still goes out within the retry budget
 * (SESSION_REFRESH_RETRY_BUDGET_MS), well inside the server's grace window.
 */
export const REFRESH_REQUEST_TIMEOUT_MS = 10_000;

/** Web Lock that serializes refreshes across tabs of this origin. */
export const REFRESH_LOCK_NAME = "semaphore:auth-refresh";

/**
 * Thrown when a refresh is not sent, or its token not kept, because the cookie's
 * session must not be used here: a server sign-out is owed, or this is an app
 * made by Safari that has not signed in yet (isOwnSessionNeeded).
 */
class UnusableSessionError extends Error {}

// In-memory access token storage.
// Stored in a module-scoped variable instead of localStorage to prevent
// XSS-based token theft. On page refresh, the token is recovered via
// silent refresh using the httpOnly refresh_token cookie.
let accessTokenInMemory: string | null = null;

/**
 * Get the current access token from in-memory storage.
 */
export function getAccessToken(): string | null {
  return accessTokenInMemory;
}

/**
 * Set the access token in in-memory storage.
 */
export function setAccessToken(token: string): void {
  accessTokenInMemory = token;
  sessionEnded = false;
  // A new session (a deliberate sign-in, or a refresh, whose token is not kept
  // while a server sign-out is owed) supersedes the old one's owed sign-out.
  clearServerSignOutOwed();
  // Likewise a sign-in in a Home Screen app: the cookie is its own now
  clearOwnSessionNeeded();
  const userId = tokenUserId(token);
  if (userId) claimComposerDrafts(userId);
}

/**
 * Set by clearTokens() (a session ended on this page) until the next
 * setAccessToken(). While set, the REST interceptor doesn't try to refresh a
 * 401: a request fired during or after the sign-out must not refresh with
 * the old session's cookie or report a second auth failure.
 */
let sessionEnded = false;

/** Whether a session ended on this page and no new one has started. */
export function hasSessionEnded(): boolean {
  return sessionEnded;
}

/**
 * The user id (`sub`) of the current access token, or null without a
 * (readable) token. Not verified: for keying local per-user state only.
 */
export function getAccessTokenUserId(): string | null {
  return accessTokenInMemory ? tokenUserId(accessTokenInMemory) : null;
}

function tokenUserId(token: string): string | null {
  try {
    const payload: unknown = JSON.parse(atob(token.split(".")[1] ?? ""));
    const sub = (payload as { sub?: unknown } | null)?.sub;
    return typeof sub === "string" && sub ? sub : null;
  } catch {
    return null;
  }
}

/**
 * localStorage flag (no user data): a sign-out could not reach the
 * server, so the httpOnly refresh cookie may still hold the old session.
 * While it is set, no refresh is sent (performRefresh), so nothing restores
 * that session silently; settleOwedServerSignOut() retries the logout.
 */
export const SERVER_SIGN_OUT_OWED_KEY = "semaphore:serverSignOutOwed";

/** Whether a server sign-out is still owed (see SERVER_SIGN_OUT_OWED_KEY). */
export function isServerSignOutOwed(): boolean {
  try {
    return localStorage.getItem(SERVER_SIGN_OUT_OWED_KEY) !== null;
  } catch {
    return false;
  }
}

export function markServerSignOutOwed(): void {
  try {
    localStorage.setItem(SERVER_SIGN_OUT_OWED_KEY, "1");
  } catch {
    // Storage unavailable: nothing to remember it in
  }
}

export function clearServerSignOutOwed(): void {
  try {
    localStorage.removeItem(SERVER_SIGN_OUT_OWED_KEY);
  } catch {
    // Storage unavailable: nothing was saved
  }
}

/**
 * Clear all auth tokens.
 * The access token is cleared from memory.
 */
export function clearTokens(): void {
  sessionGeneration++;
  accessTokenInMemory = null;
  sessionEnded = true;
  // Older builds could leave a refresh token here
  localStorage.removeItem("refreshToken");
}

/**
 * Check if a JWT token is expired (or will expire within `bufferSeconds`).
 *
 * Decodes the payload without verifying the signature — this is purely
 * a client-side convenience check before making network requests.
 *
 * @param token - The JWT string
 * @param bufferSeconds - Consider expired if within this many seconds of expiry (default 30)
 * @returns true if expired or unparseable, false if still valid
 */
export function isTokenExpired(token: string, bufferSeconds = 30): boolean {
  try {
    const parts = token.split(".");
    if (parts.length !== 3) return true;

    const payload = JSON.parse(atob(parts[1]));
    if (typeof payload.exp !== "number") return true;

    const nowSeconds = Date.now() / 1000;
    return payload.exp - bufferSeconds <= nowSeconds;
  } catch {
    return true;
  }
}


/**
 * Subscribe to token refresh events
 * @returns Unsubscribe function
 */
export function onTokenRefreshed(listener: TokenRefreshListener): () => void {
  refreshListeners.add(listener);
  return () => refreshListeners.delete(listener);
}

/**
 * Notify all listeners of a token refresh
 */
function notifyTokenRefreshed(newToken: string): void {
  refreshListeners.forEach((listener) => {
    try {
      listener(newToken);
    } catch (error) {
      logger.error("[TokenService] Error in token refresh listener:", error);
    }
  });
}

/**
 * Subscribe to "this tab's session now belongs to another account": another
 * tab signed in as someone else, and a refresh here (the tabs share the
 * cookie) answered for them. The listener gets the id of the user this tab had,
 * and is expected to reload the page; with no listener (a page outside
 * AuthGate, like /join) it reloads by itself.
 * @returns Unsubscribe function
 */
export function onAccountChanged(listener: AccountChangedListener): () => void {
  accountChangedListeners.add(listener);
  return () => accountChangedListeners.delete(listener);
}

/**
 * Subscribe to unrecoverable auth failure events.
 *
 * Fired by the HTTP interceptor when a 401 cannot be resolved by refreshing.
 * AuthGate listens for this to redirect to login.
 *
 * @returns Unsubscribe function
 */
export function onAuthFailure(listener: AuthFailureListener): () => void {
  authFailureListeners.add(listener);
  return () => authFailureListeners.delete(listener);
}

/**
 * Notify all listeners of an unrecoverable auth failure.
 * @param reason - Why the server ended the session, if it said so
 */
export function notifyAuthFailure(reason?: SignOutReason): void {
  authFailureListeners.forEach((listener) => {
    try {
      listener(reason);
    } catch (error) {
      logger.error("[TokenService] Error in auth failure listener:", error);
    }
  });
}

/**
 * Perform the actual token refresh
 */
/** Shape of the /auth/refresh response (the refresh token travels as a cookie). */
interface RefreshResponseBody {
  accessToken: string;
}

async function performRefresh(): Promise<string> {
  const generation = sessionGeneration;

  try {
    // A sign-out the server never confirmed: the cookie may still hold the
    // signed-out session, which must not come back silently.
    if (isServerSignOutOwed()) {
      throw new UnusableSessionError("A server sign-out is still owed; not refreshing");
    }

    // The cookie here may be a copy of Safari's: using it would end both
    if (isOwnSessionNeeded()) {
      throw new UnusableSessionError("This app has not signed in yet; not refreshing");
    }

    const refreshResponse = await axios.post<RefreshResponseBody>(
      getApiUrl("/auth/refresh"),
      {},
      { withCredentials: true, timeout: REFRESH_REQUEST_TIMEOUT_MS, headers: deviceIdHeaders() }
    );

    if (refreshResponse?.data?.accessToken) {
      const newToken = refreshResponse.data.accessToken;
      if (generation !== sessionGeneration) throw new SessionClearedError();
      // Looked at again: signing out while refreshing stays signed out
      if (isServerSignOutOwed()) {
        throw new UnusableSessionError("Signed out while refreshing; dropping the token");
      }

      const signedInAs = getAccessTokenUserId();
      const answeredFor = tokenUserId(newToken);
      if (signedInAs && answeredFor && signedInAs !== answeredFor) {
        // Nothing may use either account's token before the reload
        accessTokenInMemory = null;
        sessionEnded = true;
        if (accountChangedListeners.size === 0) window.location.reload();
        accountChangedListeners.forEach((listener) => listener(signedInAs));
        throw new AccountChangedError();
      }

      setAccessToken(newToken);

      logger.dev("[TokenService] Token refreshed successfully");
      notifyTokenRefreshed(newToken);
      return newToken;
    }

    throw new Error("No access token in refresh response");
  } catch (error) {
    logger.error("[TokenService] Token refresh failed:", error);
    throw error;
  }
}

/**
 * Run performRefresh() while holding a Web Lock shared by every tab of this
 * origin.
 *
 * Why: tabs share the httpOnly refresh cookie. Two tabs refreshing at the
 * same time send the same refresh token, and the server rotates it on every
 * refresh: the second request reads as token reuse, which outside a short
 * grace window revokes the whole session. With the lock, tabs refresh in
 * turn, and each sends the cookie the previous one got back. The callback
 * resolves only after the response has been handled, so the browser has
 * stored the rotated cookie before the next tab's request goes out; the
 * request timeout bounds how long one tab can hold the lock.
 *
 * Without the Web Locks API (jsdom, older browsers),
 * or when the lock request itself fails (e.g. SecurityError outside a secure
 * context), refresh without the lock. A failure of the refresh inside the
 * lock is passed on as is, never retried without the lock.
 */
async function performRefreshWithCrossTabLock(): Promise<string> {
  const locks = typeof navigator !== "undefined" ? navigator.locks : undefined;
  if (typeof locks?.request !== "function") {
    return performRefresh();
  }

  let refreshStarted = false;
  try {
    return await locks.request(REFRESH_LOCK_NAME, () => {
      refreshStarted = true;
      return performRefresh();
    });
  } catch (error) {
    if (refreshStarted) throw error;
    logger.warn(
      "[TokenService] Cross-tab refresh lock unavailable, refreshing without it:",
      error
    );
    return performRefresh();
  }
}

/** Whether a refresh failure means the server refused the session. */
function isRefusal(error: unknown): boolean {
  if (error instanceof UnusableSessionError) return true;
  // No response (network error, timeout) is not a refusal
  const status = axios.isAxiosError(error) ? error.response?.status : undefined;
  return status === 401 || status === 403;
}

/**
 * Refresh the access token, telling a refused session (sign in again) from
 * a failed attempt (try again later).
 *
 * Concurrent calls share the same refresh request.
 */
export function refreshSession(): Promise<RefreshResult> {
  // If a refresh is already in progress, wait for it
  if (refreshPromise) {
    logger.dev("[TokenService] Refresh already in progress, waiting...");
    return refreshPromise;
  }

  logger.dev("[TokenService] Starting token refresh");

  refreshPromise = performRefreshWithCrossTabLock()
    .then((token): RefreshResult => {
      // The server answers again: let refreshSessionWithRetry() ask it
      refreshCooldownUntil = 0;
      return { status: "refreshed", token };
    })
    .catch((error: unknown): RefreshResult | Promise<RefreshResult> => {
      // The page is about to reload: callers stay waiting, so none of them
      // retries its request or signs out meanwhile
      if (error instanceof AccountChangedError) return new Promise<never>(() => {});
      logger.error("[TokenService] Refresh failed:", error);
      return { status: isRefusal(error) ? "rejected" : "unavailable" };
    })
    .finally(() => {
      refreshPromise = null;
    });

  return refreshPromise;
}

/**
 * Wait `ms`, or less if a refresh elsewhere (e.g. the socket's) produces a
 * token meanwhile, or `signal` aborts.
 * @returns That token, or null when the wait ran out or was aborted
 */
function waitForBackoffOrRefresh(
  ms: number,
  signal?: AbortSignal
): Promise<string | null> {
  return new Promise((resolve) => {
    if (signal?.aborted) {
      resolve(null);
      return;
    }
    let unsubscribe = () => {};
    const finish = (token: string | null) => {
      clearTimeout(timer);
      unsubscribe();
      signal?.removeEventListener("abort", onAbort);
      resolve(token);
    };
    const onAbort = () => finish(null);
    const timer = setTimeout(() => finish(null), ms);
    unsubscribe = onTokenRefreshed((token) => finish(token));
    signal?.addEventListener("abort", onAbort);
  });
}

async function runRefreshLadder(): Promise<RefreshResult> {
  const startedAt = Date.now();
  for (let attempt = 1; ; attempt++) {
    const result = await refreshSession();
    if (result.status !== "unavailable") return result;

    const delay = nextSessionRefreshDelayMs(attempt, startedAt);
    if (delay === null) {
      logger.warn(
        `[TokenService] Refresh unavailable after ${attempt} attempts, pausing for ${REFRESH_COOLDOWN_MS}ms`
      );
      refreshCooldownUntil = Date.now() + REFRESH_COOLDOWN_MS;
      return result;
    }

    logger.warn(
      `[TokenService] Refresh unavailable, retrying in ${delay}ms (attempt ${attempt})`
    );
    const token = await waitForBackoffOrRefresh(delay);
    if (token) return { status: "refreshed", token };
  }
}

/**
 * Refresh the session, retrying while the server can't answer.
 *
 * Tries refreshSession() up to MAX_SESSION_REFRESH_ATTEMPTS times, 1s, 2s,
 * 4s apart, but sends no retry later than SESSION_REFRESH_RETRY_BUDGET_MS
 * after the first attempt (a retry past the server's grace window would end
 * the session; see sessionRefreshPolicy). Stops as soon as it is refreshed
 * or rejected (or another caller's refresh produces a token during a wait). When every attempt is
 * unavailable, calls answer unavailable at once, without a request, for
 * REFRESH_COOLDOWN_MS; any successful refresh ends that pause early.
 *
 * Concurrent calls share one ladder, so a burst of failing requests makes one
 * sequence of refresh requests, not one each.
 */
export function refreshSessionWithRetry(): Promise<RefreshResult> {
  if (retryLadderPromise) return retryLadderPromise;

  if (Date.now() < refreshCooldownUntil) {
    logger.dev("[TokenService] Refresh paused after repeated failures");
    return Promise.resolve({ status: "unavailable" });
  }

  retryLadderPromise = runRefreshLadder().finally(() => {
    retryLadderPromise = null;
  });
  return retryLadderPromise;
}

/**
 * End the pause after a failed refresh ladder (refreshSessionWithRetry), so
 * the next refresh goes out at once. For a retry the user asked for (the
 * page load's "Try again"), not for automatic retries.
 */
export function endRefreshCooldown(): void {
  refreshCooldownUntil = 0;
}

/**
 * Refresh the session, waiting for a server that can't answer: retries
 * (refreshSessionWithRetry, then again after each of its pauses) until the
 * server refreshes or refuses the session, a refresh elsewhere produces a
 * token, or `maxRounds` ladders have failed. A pause left by an earlier
 * failed ladder (e.g. the REST interceptor's) is waited out first.
 *
 * For a page load (AuthGate): when the server can't be reached, is
 * overloaded or rate-limits the refresh (429), showing the login page would
 * sign out a user whose session is fine.
 * @param signal - Stops waiting; the result is then "unavailable"
 * @param options.maxRounds - Give up ("unavailable") after this many failed
 *   ladders (default: never)
 */
export async function refreshSessionUntilAnswered(
  signal?: AbortSignal,
  { maxRounds = Infinity }: { maxRounds?: number } = {}
): Promise<RefreshResult> {
  for (let round = 1; ; round++) {
    // Before a round: the pause of the ladder that failed last, at least 1 s
    // between two rounds
    const pause = Math.max(
      refreshCooldownUntil - Date.now(),
      round > 1 ? 1000 : 0
    );
    if (pause > 0) {
      logger.warn(`[TokenService] Server unavailable, trying again in ${pause}ms`);
      const token = await waitForBackoffOrRefresh(pause, signal);
      if (token) return { status: "refreshed", token };
      if (signal?.aborted) return { status: "unavailable" };
    }

    const result = await refreshSessionWithRetry();
    if (result.status !== "unavailable" || signal?.aborted) return result;
    if (round >= maxRounds) {
      logger.warn(`[TokenService] Server unavailable after ${round} rounds, giving up`);
      return result;
    }
  }
}

/**
 * Refresh the access token
 *
 * This function is idempotent - concurrent calls will share the same refresh promise,
 * preventing multiple simultaneous refresh requests.
 *
 * @returns The new access token, or null if refresh failed (for whatever
 *   reason; see refreshSession to tell them apart)
 */
export async function refreshToken(): Promise<string | null> {
  const result = await refreshSession();
  return result.status === "refreshed" ? result.token : null;
}

/**
 * Check if a token refresh is currently in progress
 */
export function isRefreshing(): boolean {
  return refreshPromise !== null;
}

/**
 * Check if user is authenticated (has a token in storage).
 *
 * Note: This only checks for token presence, not validity.
 */
export function isAuthenticated(): boolean {
  return getAccessToken() !== null;
}
