/**
 * Authentication data shared by the classic pages and the Lounge's auth screens.
 *
 * Everything here is headless (no UI): the classic pages and the Lounge's screens import the same
 * definitions, so the two designs cannot drift apart on what a sign-out reason says or what signing
 * in does. `useSignIn` performs the exact steps the classic LoginPage does on success.
 */
import { useCallback, useEffect, useState } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import {
  ErrorCode,
  PASSWORD_MAX_LENGTH,
  PASSWORD_MIN_LENGTH,
  USERNAME_MAX_LENGTH,
  USERNAME_MIN_LENGTH,
  USERNAME_PATTERN,
} from '@semaphore-chat/shared';
import {
  authControllerForgotPasswordMutation,
  authControllerLoginMutation,
  authControllerResetPasswordMutation,
  instanceControllerGetPublicSettingsOptions,
  inviteControllerAcceptInviteMutation,
  inviteControllerGetPublicInviteOptions,
  userControllerRegisterMutation,
} from '../api-client/@tanstack/react-query.gen';
import type {
  AcceptInviteResponseDto,
  PublicInviteDto,
  PublicSettingsResponseDto,
} from '../api-client/types.gen';
import { logger } from '../utils/logger';
import { getHttpStatus } from '../utils/httpError';
import {
  getAccessToken,
  refreshSession,
  setAccessToken,
  storeElectronRefreshToken,
  type SignOutReason,
} from '../utils/tokenService';
import { isAppRoutePath } from './appRoutes';

/** Router state AuthGate passes when the server signed the user out. */
export interface LoginLocationState {
  signOutReason?: SignOutReason;
  /**
   * Where to go once signed in: the page the user was on when AuthGate sent them here, or the
   * desktop sign-in page (safeLoginReturnTo). Never trusted as sent: the sign-in screens pass it
   * through safeReturnTo (or safeLoginReturnTo) first.
   */
  returnTo?: string;
  /**
   * A line to show on the card, for a sign-in the previous screen could not
   * complete (registration creating the account, its automatic sign-in failing).
   */
  notice?: string;
}

/** The sign-in flow's own pages: never somewhere to come back to after signing in. */
const AUTH_PATHS: readonly string[] = [
  '/login',
  '/register',
  '/forgot-password',
  '/reset-password',
  '/onboarding',
  '/desktop-login',
];

/** C0 controls and DEL: rejected outright, and invisible to a reader of the URL. */
function hasControlCharacter(value: string): boolean {
  for (let index = 0; index < value.length; index += 1) {
    const code = value.charCodeAt(index);
    if (code <= 0x1f || code === 0x7f) return true;
  }
  return false;
}
/** Any whitespace at all (JS `\s`: space, tabs, newlines, and the Unicode spaces). */
const WHITESPACE = /\s/;

/**
 * Where to send the user after signing in, from the router state AuthGate (or DesktopLoginPage)
 * put there: a same-origin path of this app, or null when it is anything else.
 *
 * Router state is not in the URL, but it is still attacker-reachable (a crafted history entry, a
 * link someone else opened), so nothing about it is trusted. Only a path that starts with exactly
 * one `/` and contains no `//` (a protocol-relative host), no `\` (browsers normalise it to `/`,
 * so `/\evil.com` is `//evil.com`), no control characters and no whitespace (the URL parser strips
 * some, turning `\t//evil.com` into `//evil.com`) can be one; a scheme needs a `:` before the
 * first `/`, and here the first character is `/`. It must also not be a sign-in page (returning to
 * /login would loop), and it must be a route `routes.tsx` serves, so a stale or invented path goes
 * to the home page instead of the 404. Encoded slashes are never decoded: `/%2F%2Fevil.com` stays
 * on this origin and, matching no route, is refused.
 */
export function safeReturnTo(value: unknown): string | null {
  if (typeof value !== 'string' || !value.startsWith('/')) return null;
  if (value.includes('//') || value.includes('\\')) return null;
  if (hasControlCharacter(value) || WHITESPACE.test(value)) return null;
  const separator = value.search(/[?#]/);
  const pathname = separator === -1 ? value : value.slice(0, separator);
  // Route matching ignores case, so the sign-in pages are refused in any case too.
  const lower = pathname.toLowerCase();
  if (AUTH_PATHS.some((path) => lower === path || lower.startsWith(`${path}/`))) return null;
  // A `.` or `..` segment (or its encoded form) matches a `:param` but leads somewhere else once
  // the router resolves it.
  if (pathname.split('/').some((segment) => /^(?:\.|%2e){1,2}$/i.test(segment))) return null;
  return isAppRoutePath(pathname) ? value : null;
}

/**
 * Sign-outs worth explaining. The others (logged out, session revoked or
 * expired) are what the user expects, or not theirs to act on.
 */
export const SIGN_OUT_MESSAGES: Partial<Record<SignOutReason, string>> = {
  PASSWORD_CHANGED:
    'Your password was changed, so you were signed out. Sign in with the new password.',
  ACCOUNT_BANNED: 'You were signed out because this account was banned.',
  ACCOUNT_DELETED: 'You were signed out because this account was deleted.',
};

/** What a failed sign-in was, as far as the screen needs to say it. */
export type AuthErrorKind = 'credentials' | 'rateLimited' | 'network' | 'server';

/**
 * The kind of a failed sign-in. The server's refusals carry their status; an error with no status at
 * all is the request never reaching it (offline, DNS, a connection reset).
 */
export function authErrorKind(error: unknown): AuthErrorKind {
  const status = getHttpStatus(error);
  if (status === undefined) {
    return 'network';
  }
  if (status === 401) {
    return 'credentials';
  }
  if (status === 429) {
    return 'rateLimited';
  }
  return 'server';
}

export interface SignIn {
  /** Signs in; true once the session is set up (the caller then navigates), false on a failure. */
  submit(username: string, password: string): Promise<boolean>;
  pending: boolean;
  error: AuthErrorKind | null;
}

/** Signing in, with the session set up exactly as the classic LoginPage does it. */
export function useSignIn(): SignIn {
  const { mutateAsync, isPending, error } = useMutation(authControllerLoginMutation());

  const submit = useCallback(
    async (username: string, password: string): Promise<boolean> => {
      try {
        const response = await mutateAsync({ body: { username, password } });
        setAccessToken(response.accessToken);
        // Store refresh token for Electron clients (secure storage)
        if (response.refreshToken) {
          await storeElectronRefreshToken(response.refreshToken);
        }
        return true;
      } catch (err) {
        // Never the credentials: the kind is all the screen and the logs need.
        logger.error('Sign-in failed:', authErrorKind(err));
        return false;
      }
    },
    [mutateAsync],
  );

  return { submit, pending: isPending, error: error ? authErrorKind(error) : null };
}

/** The instance's public settings, with whether they are still loading (the registration mode). */
export interface PublicSettingsState {
  settings: PublicSettingsResponseDto | undefined;
  pending: boolean;
}

export function usePublicSettingsState(): PublicSettingsState {
  const { data, isPending } = useQuery(instanceControllerGetPublicSettingsOptions());
  return { settings: data, pending: isPending };
}

/** The instance's public settings (its name, whether registration and password reset are on). */
export function usePublicSettings(): PublicSettingsResponseDto | undefined {
  return usePublicSettingsState().settings;
}

/**
 * Whether there is a session to use. A token may exist from an earlier page (in memory), or a
 * refresh cookie may bring one back after opening a link directly: ask once, quietly. Used by the
 * classic join page and the Lounge's invite screen alike.
 */
export function useHasSession(): boolean {
  const [signedIn, setSignedIn] = useState(() => !!getAccessToken());

  useEffect(() => {
    if (signedIn) return;
    let cancelled = false;
    refreshSession().then((result) => {
      if (!cancelled && result.status === 'refreshed') setSignedIn(true);
    });
    return () => {
      cancelled = true;
    };
  }, [signedIn]);

  return signedIn;
}

/** What registering did: signed in, created but its sign-in failed, or registration itself failed. */
export type RegisterOutcome = 'signedIn' | 'signInFailed' | 'failed';

export interface RegisterInput {
  username: string;
  email: string;
  password: string;
  code?: string;
}

/**
 * The server's message for a refusal, for a card: NestJS sends a string, or an
 * array of rule messages (joined here as the classic pages do).
 */
function serverMessage(error: unknown): string | null {
  if (!error) return null;
  const message = (error as Record<string, unknown>).message;
  if (Array.isArray(message)) return message.join(', ');
  if (typeof message === 'string') return message;
  return null;
}

/**
 * The server's message for a failed registration, for the card: NestJS sends a
 * string, or an array of rule messages (joined here as the classic page does).
 */
export function registrationErrorMessage(error: unknown): string | null {
  if (!error) return null;
  return serverMessage(error) ?? 'Registration failed. Please try again.';
}

export interface Register {
  submit(input: RegisterInput): Promise<RegisterOutcome>;
  pending: boolean;
  /** The server's message after a failed registration, for the card. */
  error: string | null;
}

/** Registering, then signing in exactly as the classic RegisterPage does on success. */
export function useRegister(): Register {
  const {
    mutateAsync: registerAccount,
    isPending: registering,
    error: registerError,
  } = useMutation(userControllerRegisterMutation());
  const { submit: signIn, pending: signingIn } = useSignIn();

  const submit = useCallback(
    async ({ username, email, password, code }: RegisterInput): Promise<RegisterOutcome> => {
      const trimmedCode = code?.trim();
      try {
        await registerAccount({
          body: { username, email, password, ...(trimmedCode ? { code: trimmedCode } : {}) },
        });
      } catch (err) {
        // Never the credentials: the kind is all the screen and the logs need.
        logger.error('Registration failed:', authErrorKind(err));
        return 'failed';
      }
      return (await signIn(username, password)) ? 'signedIn' : 'signInFailed';
    },
    [registerAccount, signIn],
  );

  return {
    submit,
    pending: registering || signingIn,
    error: registrationErrorMessage(registerError),
  };
}

/** Why the server refused an invite code, for the join screen. */
export function inviteFailureMessage(error: unknown): string {
  const code =
    typeof error === 'object' && error !== null && 'errorCode' in error
      ? error.errorCode
      : undefined;
  switch (code) {
    case ErrorCode.INVITE_EXPIRED:
      return 'This invite has expired.';
    case ErrorCode.INVITE_EXHAUSTED:
      return 'This invite has reached its maximum number of uses.';
    case ErrorCode.INVITE_DISABLED:
      return 'This invite has been disabled.';
    default:
      return 'This invite link is invalid or has expired.';
  }
}

/**
 * Why an invite the server still answered cannot be used: out of uses or turned
 * off. Expiry is the server's to report (it answers 404 for it).
 */
function unusableInviteReason(invite: PublicInviteDto): string | null {
  if (invite.maxUses !== null && invite.uses >= invite.maxUses) {
    return 'This invite has reached its maximum number of uses.';
  }
  if (invite.disabled) return 'This invite has been disabled.';
  return null;
}

/** The public invite for a code, or that the code cannot be used. */
export interface InviteState {
  /** The invite, only while the code is usable. */
  invite: PublicInviteDto | undefined;
  /** The lookup is still in flight. */
  pending: boolean;
  /** No code, or the server refused it, or the invite can no longer be used. */
  unusable: boolean;
  /** Why the code cannot be used, as far as the server or the invite says. */
  reason: string | null;
}

/** The public lookup the classic join page makes, headless. */
export function useInvite(code: string | undefined): InviteState {
  const { data, isPending, error } = useQuery({
    ...inviteControllerGetPublicInviteOptions({ path: { code: code ?? '' } }),
    enabled: !!code,
    // Uses and disabled can change while the page is open; never trust a cached answer.
    staleTime: 0,
  });
  const unusableReason = data !== undefined ? unusableInviteReason(data) : null;
  const usable = data !== undefined && unusableReason === null;
  return {
    invite: usable ? data : undefined,
    pending: !!code && isPending,
    unusable: !code || (!isPending && !usable),
    reason: error !== null ? inviteFailureMessage(error) : unusableReason,
  };
}

export interface AcceptInvite {
  /**
   * Accepts the code; the communities joined, or null when the server refused
   * it. The caller navigates, as the classic page does.
   */
  accept(code: string): Promise<AcceptInviteResponseDto | null>;
  pending: boolean;
  /** The server's message after a refused accept, for the card. */
  error: string | null;
}

/** A refused accept: the server's own message, or a plain line when the request never reached it. */
function acceptErrorMessage(error: unknown): string {
  return (getHttpStatus(error) !== undefined && serverMessage(error)) || 'Something went wrong. Try again.';
}

/** Accepting an invite as a signed-in member, headless. */
export function useAcceptInvite(): AcceptInvite {
  const { mutateAsync, isPending, error } = useMutation(inviteControllerAcceptInviteMutation());

  const accept = useCallback(
    async (code: string): Promise<AcceptInviteResponseDto | null> => {
      try {
        return await mutateAsync({ path: { code } });
      } catch (err) {
        logger.error('Accepting the invite failed:', getHttpStatus(err) ?? 'no status');
        return null;
      }
    },
    [mutateAsync],
  );

  return {
    accept,
    pending: isPending,
    error: error ? acceptErrorMessage(error) : null,
  };
}

/** Why a reset request failed, as far as the screen needs to say it. */
export type ForgotPasswordErrorKind = 'rateLimited' | 'failed';

export interface ForgotPassword {
  /**
   * Sends the reset request; true once the server accepted it. The answer is the
   * same for a known and an unknown address, so the card never varies with it.
   */
  submit(email: string): Promise<boolean>;
  pending: boolean;
  error: ForgotPasswordErrorKind | null;
}

export function useForgotPassword(): ForgotPassword {
  const { mutateAsync, isPending, error } = useMutation(authControllerForgotPasswordMutation());

  const submit = useCallback(
    async (email: string): Promise<boolean> => {
      try {
        await mutateAsync({ body: { email } });
        return true;
      } catch (err) {
        logger.error('Forgot-password request failed:', getHttpStatus(err) ?? 'no status');
        return false;
      }
    },
    [mutateAsync],
  );

  return {
    submit,
    pending: isPending,
    error: error ? (getHttpStatus(error) === 429 ? 'rateLimited' : 'failed') : null,
  };
}

/**
 * Why a reset failed: the server refused the token (expired or used), refused the password (a rule
 * its class-validator enforces), or the request itself failed.
 */
export type ResetPasswordErrorKind = 'expired' | 'invalid' | 'failed';

export interface ResetPassword {
  submit(token: string, newPassword: string): Promise<boolean>;
  pending: boolean;
  error: ResetPasswordErrorKind | null;
  /** The server's rule messages for a password it refused (`'invalid'`), as for registration. */
  message: string | null;
}

/**
 * The server answers a refused reset with 400 either way: the bad token with a string message
 * (`BadRequestException('Invalid or expired reset token')`), a password that broke a rule with the
 * rule messages and `errorCode: 'VALIDATION_FAILED'` (the global validation pipe).
 */
function resetRefusalKind(error: unknown): ResetPasswordErrorKind {
  if (getHttpStatus(error) !== 400) return 'failed';
  const body = error as { message?: unknown; errorCode?: unknown };
  if (typeof body.message === 'string' || body.errorCode !== 'VALIDATION_FAILED') return 'expired';
  return 'invalid';
}

export function useResetPassword(): ResetPassword {
  const { mutateAsync, isPending, error } = useMutation(authControllerResetPasswordMutation());

  const submit = useCallback(
    async (token: string, newPassword: string): Promise<boolean> => {
      try {
        await mutateAsync({ body: { token, newPassword } });
        return true;
      } catch (err) {
        logger.error('Reset password failed:', getHttpStatus(err) ?? 'no status');
        return false;
      }
    },
    [mutateAsync],
  );

  const kind = error ? resetRefusalKind(error) : null;

  return {
    submit,
    pending: isPending,
    error: kind,
    message: kind === 'invalid' ? registrationErrorMessage(error) : null,
  };
}

/**
 * A reset token as the server issues it: 32 random bytes, written as 64
 * lowercase hex characters (backend/src/auth/password-reset.service.ts).
 * Anything else cannot be one, so the screen asks the server nothing.
 */
const RESET_TOKEN = /^[0-9a-f]{64}$/;

export function isResetTokenShape(token: string): boolean {
  return RESET_TOKEN.test(token);
}

/**
 * A string's length as the server's class-validator (validator.js) counts it: by code point, with
 * variation selectors left out. Counting UTF-16 units instead would refuse an emoji password the
 * server accepts, or accept one it refuses.
 */
export function countedLength(value: string): number {
  return Array.from(value).length - (value.match(/[\uFE0E\uFE0F]/g)?.length ?? 0);
}

/** The username rules the server enforces, as a message for the field, or null when it passes. */
export function validateUsername(value: string): string | null {
  const length = countedLength(value);
  if (length < USERNAME_MIN_LENGTH) {
    return `Username must be at least ${USERNAME_MIN_LENGTH} characters.`;
  }
  if (length > USERNAME_MAX_LENGTH) {
    return `Username must be at most ${USERNAME_MAX_LENGTH} characters.`;
  }
  if (!USERNAME_PATTERN.test(value)) {
    return 'Usernames can only contain letters, numbers, underscores, and hyphens.';
  }
  return null;
}

/** The password rules the server enforces, as a message for the field, or null when it passes. */
export function validatePassword(value: string): string | null {
  const length = countedLength(value);
  if (length < PASSWORD_MIN_LENGTH) {
    return `Password must be at least ${PASSWORD_MIN_LENGTH} characters.`;
  }
  if (length > PASSWORD_MAX_LENGTH) {
    return `Password must be at most ${PASSWORD_MAX_LENGTH} characters.`;
  }
  return null;
}
