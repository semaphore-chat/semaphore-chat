/**
 * The headless half of "Sign in with browser" for the native apps (#442, #1170): the
 * confirm/hand-over/cancelled phase machine, the approve call that mints the one-use code, and the
 * redirect to the app: the desktop app's loopback listener, or the Android app's package (an `intent:`
 * URL). The classic page and the Lounge's screen render the same states with their own look; neither
 * owns any of this. The password, the code and the challenge stay here: nothing is logged or stored,
 * and the hand-over URL is never rendered into the page.
 *
 * The page's own `utils/desktopLogin` stays where it is: it validates the link's parameters and builds the
 * callback URLs, and the screens import it for their return-to check.
 */
import { useCallback, useMemo, useRef, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import { useSearchParams } from 'react-router-dom';
import { authControllerAuthorizeDesktopLoginMutation } from '../api-client/@tanstack/react-query.gen';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useLogout } from '../hooks/useLogout';
import { getHttpStatus } from '../utils/httpError';
import { logger } from '../utils/logger';
import {
  DESKTOP_LOGIN_PATH,
  desktopCallbackUrl,
  desktopCancelUrl,
  parseDesktopLoginParams,
  type DesktopLoginParams,
} from '../utils/desktopLogin';

export type DesktopLoginPhase = 'confirm' | 'handing-over' | 'cancelled';

/**
 * Replace, not assign: neither the callback URL (with its code) nor this
 * confirm page stays in the browser's history, so Back can't replay either.
 * The Android app's `intent:` URL goes the same way.
 */
const defaultRedirect = (url: string) => window.location.replace(url);

export interface DesktopLoginOptions {
  /** Sends the browser to the app's loopback listener. A seam for tests and stories. */
  redirect?: (url: string) => void;
  /** Start in another state (stories). */
  initialPhase?: DesktopLoginPhase;
  /** Start with the password filled in (stories). */
  initialPassword?: string;
}

/**
 * Why the last approve failed, in terms the screens can render with their own fixed copy: a server
 * message is never shown to the reader.
 */
export type DesktopLoginErrorKind =
  | 'wrongPassword'
  | 'rateLimited'
  | 'sessionEnded'
  | 'network'
  | 'failed';

/** The signed-in account, as the confirm screen names it. */
export interface DesktopLoginUser {
  username: string;
  displayName: string | null;
}

export interface DesktopLogin {
  /** The link's parameters, or null when any is missing or malformed. */
  params: DesktopLoginParams | null;
  phase: DesktopLoginPhase;
  password: string;
  setPassword(value: string): void;
  user: DesktopLoginUser | undefined;
  /** The current account is still being loaded. */
  userLoading: boolean;
  /** The approve request is running. */
  pending: boolean;
  /** Why the last approve failed. */
  error: unknown;
  /** The server refused the account password (403). */
  wrongPassword: boolean;
  /** Which refusal the last approve hit, or null when it has not failed. */
  errorKind: DesktopLoginErrorKind | null;
  /** Everything the confirm form needs before it can approve. */
  canApprove: boolean;
  /** Mints a code for the link's challenge and hands the browser to the app. */
  approve(): Promise<void>;
  /** Tells the app the user cancelled, so it stops waiting. */
  cancel(): void;
  /** Signs out and comes back here, for someone else to approve. */
  notMe(): void;
  /**
   * After approving for the Android app: the browser may not have opened the app by itself (no recent
   * tap), so the screen offers "Return to the app", which hands the same code over again.
   */
  canReturnToApp: boolean;
  /** Hands the approved code to the Android app again. Nothing before approval, or for the desktop app. */
  returnToApp(): void;
  logoutLoading: boolean;
}

/** Classify the failure by HTTP status; an error with no status is a fetch that never reached the server. */
function kindOf(error: unknown): DesktopLoginErrorKind | null {
  if (!error) return null;
  const status = getHttpStatus(error);
  if (status === undefined) return 'network';
  switch (status) {
    case 403:
      return 'wrongPassword';
    case 429:
      return 'rateLimited';
    case 401:
      return 'sessionEnded';
    default:
      return 'failed';
  }
}

/**
 * The browser's side of approving a desktop sign-in. Nothing happens without `approve()`: a link someone
 * else sent can't sign anything in on its own, and the code only ever goes to 127.0.0.1.
 */
export function useDesktopLogin({
  redirect = defaultRedirect,
  initialPhase = 'confirm',
  initialPassword = '',
}: DesktopLoginOptions = {}): DesktopLogin {
  const [searchParams] = useSearchParams();
  const params = useMemo(() => parseDesktopLoginParams(searchParams), [searchParams]);
  const { user, isLoading: userLoading } = useCurrentUser();
  const { handleLogout, logoutLoading } = useLogout();
  const [phase, setPhase] = useState<DesktopLoginPhase>(initialPhase);
  const [password, setPassword] = useState(initialPassword);
  const authorize = useMutation(authControllerAuthorizeDesktopLoginMutation());
  // Synchronous re-entry guard: `authorize.isPending` only turns true after a render.
  const inFlight = useRef(false);
  // The Android hand-over URL, held for "Return to the app": in a ref, never in the page.
  const handOver = useRef<string | null>(null);
  const [handedOver, setHandedOver] = useState(false);
  const phaseRef = useRef(phase);
  phaseRef.current = phase;

  const approve = useCallback(async () => {
    // A link with no parameters has nothing to approve, and the form can't be shown for it.
    if (!params || !password || !user || inFlight.current || phase !== 'confirm') return;
    inFlight.current = true;
    try {
      const { code } = await authorize.mutateAsync({
        body: { codeChallenge: params.challenge, codeChallengeMethod: 'S256', password },
      });
      setPhase('handing-over');
      const url = desktopCallbackUrl(params, code);
      if (params.app === 'android') {
        handOver.current = url;
        setHandedOver(true);
      }
      redirect(url);
    } catch (err) {
      // Never the password or the code: only the failure itself.
      logger.error('[DesktopLogin] approving the desktop sign-in failed:', err);
    } finally {
      if (phaseRef.current === 'confirm') inFlight.current = false;
    }
  }, [params, password, user, authorize, phase, redirect]);

  const cancel = useCallback(() => {
    if (!params || authorize.isPending || inFlight.current || phase !== 'confirm') return;
    setPhase('cancelled');
    redirect(desktopCancelUrl(params));
  }, [params, authorize.isPending, phase, redirect]);

  const returnToApp = useCallback(() => {
    if (phaseRef.current !== 'handing-over' || !handOver.current) return;
    redirect(handOver.current);
  }, [redirect]);

  const notMe = useCallback(() => {
    void handleLogout({ returnTo: `${DESKTOP_LOGIN_PATH}?${searchParams.toString()}` });
  }, [handleLogout, searchParams]);

  const error = authorize.error;
  return {
    params,
    phase,
    password,
    setPassword,
    user,
    userLoading,
    pending: authorize.isPending,
    error,
    wrongPassword: getHttpStatus(error) === 403,
    errorKind: kindOf(error),
    canApprove: Boolean(password) && !authorize.isPending && !userLoading && Boolean(user),
    approve,
    cancel,
    notMe,
    logoutLoading,
    canReturnToApp: phase === 'handing-over' && handedOver,
    returnToApp,
  };
}
