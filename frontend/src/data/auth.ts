/**
 * Authentication data shared by the classic pages and the Lounge's auth screens.
 *
 * Everything here is headless (no UI): the classic pages and the Lounge's screens import the same
 * definitions, so the two designs cannot drift apart on what a sign-out reason says or what signing
 * in does. `useSignIn` performs the exact steps the classic LoginPage does on success.
 */
import { useCallback } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import {
  authControllerLoginMutation,
  instanceControllerGetPublicSettingsOptions,
} from '../api-client/@tanstack/react-query.gen';
import type { PublicSettingsResponseDto } from '../api-client/types.gen';
import { logger } from '../utils/logger';
import { getHttpStatus } from '../utils/httpError';
import {
  setAccessToken,
  storeElectronRefreshToken,
  type SignOutReason,
} from '../utils/tokenService';

/** Router state AuthGate passes when the server signed the user out. */
export interface LoginLocationState {
  signOutReason?: SignOutReason;
  /**
   * Where to go once signed in: only the desktop sign-in page
   * (safeLoginReturnTo), which sends signed-out users here first.
   */
  returnTo?: string;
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

/** The instance's public settings (its name, whether registration and password reset are on). */
export function usePublicSettings(): PublicSettingsResponseDto | undefined {
  return useQuery(instanceControllerGetPublicSettingsOptions()).data;
}
