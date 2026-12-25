/**
 * The headless half of "Sign in with browser" for the native apps (#442, #1170): the
 * confirm/hand-over/cancelled phase machine, the approve call that mints the one-use code, and the
 * redirect to the app: the desktop app's loopback listener, or the Android app's package (an `intent:`
 * URL). The screen renders these states; it
 * owns none of this. The password, the code and the challenge stay here: nothing is logged or stored,
 * and the hand-over URL is never rendered into the page.
 *
 * The page's own `utils/desktopLogin` stays where it is: it validates the link's parameters and builds the
 * callback URLs, and the screens import it for their return-to check.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import { ErrorCode } from '@semaphore-chat/shared';
import { useSearchParams } from 'react-router-dom';
import {
  authControllerAuthorizeDesktopLoginMutation,
  authMethodsControllerMethodsOptions,
  oidcControllerStartLinkedMutation,
} from '../api-client/@tanstack/react-query.gen';
import { usePublicSettings } from './auth';
import {
  appAsked,
  clearApproval,
  errorCodeOf,
  goToServer,
  markAppAsked,
  oidcErrorMessage,
  readApproval,
  rememberAttempt,
} from './oidc';
import { leavePage } from '../utils/leavePage';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useLogout } from '../hooks/useLogout';
import { getHttpStatus } from '../utils/httpError';
import { logger } from '../utils/logger';
import {
  DESKTOP_LOGIN_PATH,
  desktopCallbackUrl,
  desktopCancelUrl,
  isViaProvider,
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
  | 'providerExpired'
  | 'providerNotLinked'
  | 'providerNotFresh'
  | 'providerOff'
  | 'noPassword'
  | 'passwordOff'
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
  /** How this account can prove itself; with the provider off it is the password, as before. */
  proof: DesktopLoginProof;
}

export interface DesktopLoginProof {
  /** Still asking the server which ways this account has. */
  loading: boolean;
  /** Offer the password field. */
  password: boolean;
  /** Password sign-in is off on this server. */
  passwordOff: boolean;
  /** The provider's button text, when this account can prove itself there. */
  providerButton: string | null;
  /** Already proved at the provider: one click approves. */
  confirmed: boolean;
  /** Going to the provider. */
  leaving: boolean;
  /** Why the provider could not be started. */
  error: string | null;
  confirmAtProvider(): Promise<void>;
}

/** Classify the failure by HTTP status; an error with no status is a fetch that never reached the server. */
function kindOf(error: unknown): DesktopLoginErrorKind | null {
  if (!error) return null;
  switch (errorCodeOf(error)) {
    case ErrorCode.OIDC_FLOW_EXPIRED:
      return 'providerExpired';
    case ErrorCode.OIDC_NOT_LINKED:
      return 'providerNotLinked';
    case ErrorCode.OIDC_PROVIDER_FAILED:
      return 'providerNotFresh';
    case ErrorCode.OIDC_OFF:
      return 'providerOff';
    case ErrorCode.NO_PASSWORD:
      return 'noPassword';
    case ErrorCode.PASSWORD_SIGN_IN_OFF:
      return 'passwordOff';
  }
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

  // Provider off, or a server that doesn't know about providers: the password, as before.
  const settings = usePublicSettings();
  const provider = settings?.oidc ?? null;
  // Off, the server refuses a password here too.
  const passwordSignIn = settings?.passwordSignIn !== false;
  const methods = useQuery({
    ...authMethodsControllerMethodsOptions(),
    enabled: provider !== null && Boolean(user),
  });
  const [approved, setApproved] = useState(() => (params ? readApproval(params.challenge) : null));
  const startLinked = useMutation(oidcControllerStartLinkedMutation());
  const [leaving, setLeaving] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);
  const linked = provider !== null && methods.data?.provider?.linked === true;
  const search = searchParams.toString();

  const { mutateAsync: startConfirm } = startLinked;
  const confirmAtProvider = useCallback(async () => {
    if (!params || !provider) return;
    setStartError(null);
    setLeaving(true);
    const returnTo = `${DESKTOP_LOGIN_PATH}?${search}`;
    try {
      if (goToServer(provider.startUrl, returnTo)) return;
      markAppAsked(params.challenge);
      const { url, flow } = await startConfirm({
        body: { purpose: 'confirm', codeChallenge: params.challenge },
      });
      rememberAttempt(flow, { purpose: 'confirm', returnTo, challenge: params.challenge });
      leavePage(url);
    } catch (err) {
      logger.error('[DesktopLogin] starting the provider check failed:', getHttpStatus(err) ?? 'no status');
      setLeaving(false);
      setStartError(oidcErrorMessage(errorCodeOf(err), getHttpStatus(err)));
    }
  }, [params, provider, search, startConfirm]);

  // The app's button named the provider: go there without a click, once per app sign-in.
  const autoConfirm =
    linked &&
    !approved &&
    phase === 'confirm' &&
    params !== null &&
    isViaProvider(searchParams) &&
    !appAsked(params.challenge);
  const autoStarted = useRef(false);
  useEffect(() => {
    if (!autoConfirm || autoStarted.current) return;
    autoStarted.current = true;
    void confirmAtProvider();
  }, [autoConfirm, confirmAtProvider]);

  const passwordOffered =
    passwordSignIn && !approved && (provider === null || methods.data?.hasPassword !== false);

  const approve = useCallback(async () => {
    // A link with no parameters has nothing to approve, and the form can't be shown for it.
    if (!params || !(approved || password) || !user || inFlight.current || phase !== 'confirm') return;
    inFlight.current = true;
    try {
      const { code } = await authorize.mutateAsync({
        body: {
          codeChallenge: params.challenge,
          codeChallengeMethod: 'S256',
          ...(approved ? { oidcFlow: approved } : { password }),
        },
      });
      clearApproval();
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
      // The server won't take this provider sign-in again: back to proving it anew.
      if (approved && errorCodeOf(err)) {
        clearApproval();
        setApproved(null);
      }
    } finally {
      if (phaseRef.current === 'confirm') inFlight.current = false;
    }
  }, [params, password, approved, user, authorize, phase, redirect]);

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
    canApprove: Boolean(approved || password) && !authorize.isPending && !userLoading && Boolean(user),
    approve,
    cancel,
    notMe,
    logoutLoading,
    proof: {
      loading: provider !== null && !approved && methods.isLoading,
      password: passwordOffered,
      passwordOff: !passwordSignIn,
      providerButton: linked && !approved ? provider.buttonText : null,
      confirmed: approved !== null,
      leaving: leaving || autoConfirm,
      error: startError,
      confirmAtProvider,
    },
    canReturnToApp: phase === 'handing-over' && handedOver,
    returnToApp,
  };
}
