/**
 * Signing in with the instance's own provider: starting the attempt, what the page remembers while it
 * is away, what `/#/oidc` does when the browser comes back, and the words for each refusal. Headless;
 * the screens live in shell/lounge/auth, and the settings and admin pages reuse these pieces.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { ErrorCode } from '@semaphore-chat/shared';
import {
  oidcControllerConfirmLinkMutation,
  oidcControllerCreateMutation,
  oidcControllerLinkExistingMutation,
  oidcControllerResolveMutation,
  oidcControllerStartMutation,
  userControllerGetProfileOptions,
} from '../api-client/@tanstack/react-query.gen';
import type { OidcResolveResponseDto } from '../api-client/types.gen';
import { DESKTOP_LOGIN_PATH, parseDesktopLoginParams, safeLoginReturnTo } from '../utils/desktopLogin';
import { getHttpStatus } from '../utils/httpError';
import { leavePage } from '../utils/leavePage';
import { logger } from '../utils/logger';
import { allowAutoLaunch, blockAutoLaunch } from '../utils/autoLaunch';
import { refreshSession, setAccessToken } from '../utils/tokenService';
import { safeReturnTo } from './auth';

export { allowAutoLaunch, autoLaunchBlocked, blockAutoLaunch } from '../utils/autoLaunch';

/** The server's error code, if the refusal carries one. */
export function errorCodeOf(error: unknown): string | undefined {
  if (typeof error !== 'object' || error === null) return undefined;
  const { errorCode } = error as { errorCode?: unknown };
  return typeof errorCode === 'string' ? errorCode : undefined;
}

/** What each refusal means and what to do. A server message is never shown. */
const MESSAGES: Partial<Record<string, string>> = {
  [ErrorCode.OIDC_FLOW_EXPIRED]: 'That sign-in took too long or was already used. Start again.',
  [ErrorCode.OIDC_OFF]:
    'Signing in this way has been turned off. Sign in with your username and password, or ask an administrator.',
  [ErrorCode.OIDC_PROVIDER_FAILED]:
    "The sign-in provider didn't finish the sign-in. Try again, or ask an administrator.",
  [ErrorCode.OIDC_ALREADY_LINKED]:
    'That account or sign-in is already connected to another one. Ask an administrator.',
  [ErrorCode.OIDC_NOT_LINKED]:
    "That isn't the sign-in connected to this account. Sign in there as yourself, then try again.",
  [ErrorCode.OIDC_NO_NEW_ACCOUNTS]:
    "New accounts can't be made this way on this server. Ask an administrator for one.",
  [ErrorCode.ACCOUNT_BANNED]: 'This account is banned. Ask an administrator.',
  [ErrorCode.USERNAME_TAKEN]: 'That username is taken. Choose another one.',
  [ErrorCode.PASSWORD_SIGN_IN_OFF]:
    'Password sign-in is turned off on this server. Use the other sign-in button.',
  [ErrorCode.NO_PASSWORD]: 'This account has no password. Ask an administrator to set one.',
};

export function oidcErrorMessage(code: string | undefined, status?: number): string {
  if (code && MESSAGES[code]) return MESSAGES[code];
  if (status === 429) return 'Too many attempts. Wait a few minutes and try again.';
  if (status === undefined && !code) return "Couldn't reach the server. Check your connection and try again.";
  return "That didn't work. Try again, or ask an administrator.";
}

const messageFor = (error: unknown) => oidcErrorMessage(errorCodeOf(error), getHttpStatus(error));

/** `startUrl` is the server's own `/#/login`: the same address with another path. */
function serverUrl(startUrl: string, path: string): string {
  return `${startUrl.replace(/#.*$/, '')}#${path}`;
}

/**
 * The sign-in cookie only comes back to the server's own address, so a page open on another one
 * goes there first. True when it left.
 */
export function goToServer(startUrl: string, path: string): boolean {
  if (new URL(startUrl).origin === window.location.origin) return false;
  leavePage(serverUrl(startUrl, path));
  return true;
}

/** What the page keeps (this tab) while the browser is at the provider. */
export interface OidcAttempt {
  purpose: 'signIn' | 'confirm' | 'link';
  /** Checked again when used. */
  returnTo?: string;
  inviteCode?: string;
  /** The waiting app's PKCE challenge. */
  challenge?: string;
  /** `confirm` for a sign-in code (`data/deviceLink`): what the sign-in was started with. */
  codeNonce?: string;
  /** With `codeNonce`: the sign-in is for starting encrypted chats over (`data/startOver`), not for a code. */
  proofFor?: 'e2eeList';
}

const ATTEMPT = 'semaphore:oidc:attempt:';
const APPROVAL = 'semaphore:oidc:approval';
const ASKED = 'semaphore:oidc:asked:';

function store(key: string, value: string | null): void {
  try {
    if (value === null) sessionStorage.removeItem(key);
    else sessionStorage.setItem(key, value);
  } catch {
    // Storage blocked: the sign-in still works, only the way back is lost.
  }
}

function read<T>(key: string): T | null {
  try {
    const raw = sessionStorage.getItem(key);
    return raw === null ? null : (JSON.parse(raw) as T);
  } catch {
    return null;
  }
}

export function rememberAttempt(flow: string, attempt: OidcAttempt): void {
  store(ATTEMPT + flow, JSON.stringify(attempt));
}

export function readAttempt(flow: string): OidcAttempt | null {
  return read<OidcAttempt>(ATTEMPT + flow);
}

/** A provider sign-in that approves the app waiting with `challenge` (the server takes it once, for 5 minutes). */
export function readApproval(challenge: string): string | null {
  const approval = read<{ flow: string; challenge: string }>(APPROVAL);
  return approval?.challenge === challenge ? approval.flow : null;
}

export function saveApproval(flow: string, challenge: string): void {
  store(APPROVAL, JSON.stringify({ flow, challenge }));
}

export function clearApproval(): void {
  store(APPROVAL, null);
}

/** A provider sign-in that lets this page make a sign-in code (the server takes it once, for 5 minutes). */
export interface CodeProof {
  flow: string;
  nonce: string;
}

const CODE_PROOF = 'semaphore:oidc:code-proof';

/** Kept until it is sent (or the person gives up): the server takes it once. */
export function readCodeProof(): CodeProof | null {
  return read<CodeProof>(CODE_PROOF);
}

export function clearCodeProof(): void {
  store(CODE_PROOF, null);
}

const LIST_PROOF = 'semaphore:oidc:list-proof';

/** A provider sign-in that lets this page start over (the server takes it once, for 5 minutes). */
export function readListProof(): CodeProof | null {
  return read<CodeProof>(LIST_PROOF);
}

export function clearListProof(): void {
  store(LIST_PROOF, null);
}

function keepCodeProof(flow: string, attempt: OidcAttempt | null): void {
  if (!attempt?.codeNonce) return;
  store(attempt.proofFor === 'e2eeList' ? LIST_PROOF : CODE_PROOF, JSON.stringify({ flow, nonce: attempt.codeNonce }));
}

/** The app sign-in was already sent to the provider once: it must not go again by itself. */
export function appAsked(challenge: string): boolean {
  return read(ASKED + challenge) !== null;
}

export function markAppAsked(challenge: string): void {
  store(ASKED + challenge, '1');
}

/** The challenge of the app waiting behind a return address, if it is the app sign-in page. */
function challengeOf(returnTo: string | undefined): string | undefined {
  const page = safeLoginReturnTo(returnTo);
  if (!page) return undefined;
  return parseDesktopLoginParams(new URLSearchParams(page.split('?')[1] ?? ''))?.challenge;
}

function inviteOf(returnTo: string | undefined): string | undefined {
  const code = returnTo?.match(/^\/join\/([^/?#]+)$/)?.[1];
  return code === undefined ? undefined : decodeURIComponent(code);
}

export interface StartSignIn {
  start(returnTo?: string): Promise<void>;
  /** Starting, or already leaving for the provider. */
  leaving: boolean;
  /** Why it did not start. */
  error: string | null;
}

/** Sends the browser to the provider, or first to the server's own address. */
export function useStartSignIn(startUrl: string | undefined): StartSignIn {
  const { mutateAsync } = useMutation(oidcControllerStartMutation());
  const [leaving, setLeaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const busy = useRef(false);

  // Back from the provider can restore this page as it was left.
  useEffect(() => {
    const restored = (event: PageTransitionEvent) => {
      if (!event.persisted) return;
      busy.current = false;
      setLeaving(false);
    };
    window.addEventListener('pageshow', restored);
    return () => window.removeEventListener('pageshow', restored);
  }, []);

  const start = useCallback(
    async (returnTo?: string) => {
      if (!startUrl || busy.current) return;
      busy.current = true;
      setLeaving(true);
      setError(null);
      // Failed, cancelled or left with Back: it does not start again by itself.
      blockAutoLaunch();
      const challenge = challengeOf(returnTo);
      try {
        if (goToServer(startUrl, returnTo ?? '/login')) return;
        if (challenge) markAppAsked(challenge);
        const { url, flow } = await mutateAsync({ body: challenge ? { codeChallenge: challenge } : {} });
        rememberAttempt(flow, {
          purpose: 'signIn',
          returnTo,
          inviteCode: inviteOf(returnTo),
          challenge,
        });
        leavePage(url);
      } catch (err) {
        logger.error('Starting the provider sign-in failed:', getHttpStatus(err) ?? 'no status');
        busy.current = false;
        setLeaving(false);
        setError(messageFor(err));
      }
    },
    [startUrl, mutateAsync],
  );

  return { start, leaving, error };
}

/** What `/#/oidc` shows. */
export type OidcReturnState =
  | { step: 'working' }
  /** Nothing to do but go back. */
  | { step: 'failed'; message: string; app: boolean }
  /** First sign-in with this provider identity. */
  | { step: 'account'; account: OidcNewAccount }
  /** A link started in settings, waiting for the yes. */
  | { step: 'confirmLink'; label: string | undefined; username: string | undefined };

export interface OidcNewAccount {
  canCreate: boolean;
  suggestedUsername: string;
  label?: string;
  emailInUse: boolean;
}

export interface OidcReturn {
  state: OidcReturnState;
  /** Why the last create, connect or confirm was refused. */
  error: string | null;
  /** The refusal was about the chosen username. */
  usernameTaken: boolean;
  pending: boolean;
  create(username: string): Promise<void>;
  linkExisting(username: string, password: string): Promise<void>;
  confirmLink(): Promise<void>;
  /** Back to where the person can start again. */
  back(): void;
}

/** Refusals after which this attempt is over. */
const FINAL_CODES: readonly string[] = [
  ErrorCode.OIDC_FLOW_EXPIRED,
  ErrorCode.OIDC_OFF,
  ErrorCode.OIDC_PROVIDER_FAILED,
  ErrorCode.ACCOUNT_BANNED,
];

export function useOidcReturn(): OidcReturn {
  const [params] = useSearchParams();
  const flow = params.get('flow');
  const callbackError = params.get('error');
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [attempt] = useState(() => (flow ? readAttempt(flow) : null));
  const app = attempt?.challenge !== undefined;

  const resolve = useMutation(oidcControllerResolveMutation());
  const creation = useMutation(oidcControllerCreateMutation());
  const linking = useMutation(oidcControllerLinkExistingMutation());
  const confirmation = useMutation(oidcControllerConfirmLinkMutation());

  const [state, setState] = useState<OidcReturnState>(() => {
    if (callbackError) return { step: 'failed', message: oidcErrorMessage(callbackError, 400), app };
    if (!flow) {
      return { step: 'failed', message: oidcErrorMessage(ErrorCode.OIDC_FLOW_EXPIRED), app };
    }
    return { step: 'working' };
  });
  const [error, setError] = useState<string | null>(null);
  const [usernameTaken, setUsernameTaken] = useState(false);
  // An invite the server no longer knows is dropped, so the account can still be made.
  const inviteCode = useRef(attempt?.inviteCode);

  const fail = useCallback(
    (message: string) => {
      blockAutoLaunch();
      setState({ step: 'failed', message, app });
    },
    [app],
  );

  const destination = useCallback(
    () => safeLoginReturnTo(attempt?.returnTo) ?? safeReturnTo(attempt?.returnTo) ?? '/',
    [attempt],
  );

  const signedIn = useCallback(
    (accessToken: string, joinedByInvite: boolean) => {
      setAccessToken(accessToken);
      allowAutoLaunch();
      if (flow && attempt?.challenge) saveApproval(flow, attempt.challenge);
      const to = destination();
      // The invite was redeemed with the new account: there is nothing left to accept.
      navigate(joinedByInvite && to.startsWith('/join/') ? '/' : to, { replace: true });
    },
    [flow, attempt, destination, navigate],
  );

  const onResolved = useCallback(
    async (result: OidcResolveResponseDto) => {
      switch (result.status) {
        case 'signedIn':
          signedIn(result.accessToken!, false);
          return;
        case 'confirmed':
          if (flow && attempt?.challenge) saveApproval(flow, attempt.challenge);
          if (flow) keepCodeProof(flow, attempt);
          navigate(destination(), { replace: true });
          return;
        case 'newAccount':
          setState({
            step: 'account',
            account: {
              canCreate: result.canCreate ?? false,
              suggestedUsername: result.suggestedUsername ?? '',
              label: result.label,
              emailInUse: result.emailInUse ?? false,
            },
          });
          return;
        case 'confirmLink': {
          // Saving the link needs this browser's session: the page was just loaded afresh.
          const refreshed = await refreshSession();
          if (refreshed.status !== 'refreshed') {
            fail('Sign in again, then connect the account from your settings.');
            return;
          }
          const profile = await queryClient
            .fetchQuery(userControllerGetProfileOptions())
            .catch(() => undefined);
          setState({ step: 'confirmLink', label: result.label, username: profile?.username });
          return;
        }
      }
    },
    [signedIn, flow, attempt, navigate, destination, fail, queryClient],
  );

  // The server answers an attempt once, so it is asked once.
  const asked = useRef(false);
  const { mutateAsync: resolveFlow } = resolve;
  useEffect(() => {
    if (callbackError || !flow) {
      blockAutoLaunch();
      return;
    }
    if (asked.current) return;
    asked.current = true;
    resolveFlow({ body: { flow } })
      .then(onResolved)
      .catch((err: unknown) => {
        logger.error('Finishing the provider sign-in failed:', getHttpStatus(err) ?? 'no status');
        fail(messageFor(err));
      });
  }, [callbackError, flow, resolveFlow, onResolved, fail]);

  const refused = useCallback(
    (err: unknown, fallback?: string) => {
      const code = errorCodeOf(err);
      logger.error('The provider sign-in was refused:', getHttpStatus(err) ?? 'no status');
      if (code && FINAL_CODES.includes(code)) {
        fail(messageFor(err));
        return;
      }
      setUsernameTaken(code === ErrorCode.USERNAME_TAKEN);
      setError(fallback ?? messageFor(err));
    },
    [fail],
  );

  const create = useCallback(
    async (username: string) => {
      if (!flow) return;
      setError(null);
      setUsernameTaken(false);
      const code = inviteCode.current;
      try {
        const { accessToken } = await creation.mutateAsync({
          body: { flow, username, ...(code ? { inviteCode: code } : {}) },
        });
        signedIn(accessToken, Boolean(code));
      } catch (err) {
        if (code && getHttpStatus(err) === 404) {
          inviteCode.current = undefined;
          refused(err, "That invite no longer works. Choose Create account again to continue without it.");
          return;
        }
        if (errorCodeOf(err) === ErrorCode.OIDC_NO_NEW_ACCOUNTS) {
          setState((current) =>
            current.step === 'account'
              ? { step: 'account', account: { ...current.account, canCreate: false } }
              : current,
          );
        }
        // A broken rule (400) comes with the server's own words for it.
        refused(err, errorCodeOf(err) === ErrorCode.VALIDATION_FAILED ? "That username isn't allowed." : undefined);
      }
    },
    [flow, creation, signedIn, refused],
  );

  const linkExisting = useCallback(
    async (username: string, password: string) => {
      if (!flow) return;
      setError(null);
      setUsernameTaken(false);
      try {
        const { accessToken } = await linking.mutateAsync({ body: { flow, username, password } });
        signedIn(accessToken, false);
      } catch (err) {
        const wrong = getHttpStatus(err) === 401 && errorCodeOf(err) !== ErrorCode.ACCOUNT_BANNED;
        refused(err, wrong ? 'Wrong username or password.' : undefined);
      }
    },
    [flow, linking, signedIn, refused],
  );

  const confirmLink = useCallback(async () => {
    if (!flow) return;
    setError(null);
    try {
      await confirmation.mutateAsync({ body: { flow } });
      navigate(destination(), { replace: true });
    } catch (err) {
      refused(err);
    }
  }, [flow, confirmation, navigate, destination, refused]);

  const back = useCallback(() => {
    const to = destination();
    // The app sign-in page and settings sort out a missing session themselves.
    if (to.startsWith(DESKTOP_LOGIN_PATH) || (attempt && attempt.purpose !== 'signIn')) {
      navigate(to, { replace: true });
      return;
    }
    navigate('/login', { replace: true, state: to === '/' ? undefined : { returnTo: to } });
  }, [destination, attempt, navigate]);

  return {
    state,
    error,
    usernameTaken,
    pending: creation.isPending || linking.isPending || confirmation.isPending,
    create,
    linkExisting,
    confirmLink,
    back,
  };
}
