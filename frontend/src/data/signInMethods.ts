/**
 * Settings > Sessions > Sign-in methods: whether the account has a password and is connected to the
 * instance's provider (`GET auth/methods`), connecting it (`start-linked`, then `/#/oidc` finishes)
 * and disconnecting it.
 *
 * Headless: no UI imports.
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  authMethodsControllerMethodsOptions,
  oidcControllerStartLinkedMutation,
  oidcControllerUnlinkMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { AuthMethodsResponseDto, ErrorResponseDto } from '../api-client/types.gen';
import { ErrorCode } from '@semaphore-chat/shared';
import { getHttpStatus } from '../utils/httpError';
import { leavePage } from '../utils/leavePage';
import { byMutation } from '../utils/operationKey';
import { errorCodeOf, oidcErrorMessage, rememberAttempt } from './oidc';

/** Where `/#/oidc` comes back to after connecting. */
export const SIGN_IN_METHODS_PATH = '/settings/sessions';

/** Why connecting or disconnecting was refused. */
export function signInMethodErrorMessage(error: unknown): string {
  const code = errorCodeOf(error);
  const status = getHttpStatus(error);
  if (status === 403 && !code) return 'Wrong password.';
  if (code === ErrorCode.PASSWORD_SIGN_IN_OFF) {
    return "Password sign-in is off on this server, so this can't be disconnected.";
  }
  return oidcErrorMessage(code, status);
}

const START_KEY = byMutation('oidcControllerStartLinked');
const UNLINK_KEY = byMutation('oidcControllerUnlink');

export function useSignInMethods(enabled: boolean): {
  methods: AuthMethodsResponseDto | undefined;
  query: UseQueryResult<AuthMethodsResponseDto, ErrorResponseDto>;
  /** Checks the password and sends the browser to the provider. */
  connect(password: string): Promise<void>;
  disconnect(password: string): Promise<void>;
  /** Forgets the requests, which hold the password. */
  forget(): void;
} {
  const queryClient = useQueryClient();
  const query = useQuery({ ...authMethodsControllerMethodsOptions(), enabled });
  const { mutateAsync: start, reset: resetStart } = useMutation({
    ...oidcControllerStartLinkedMutation(),
    mutationKey: START_KEY,
  });
  const { mutateAsync: unlink, reset: resetUnlink } = useMutation({
    ...oidcControllerUnlinkMutation(),
    mutationKey: UNLINK_KEY,
  });

  const connect = useCallback(
    async (password: string) => {
      const { url, flow } = await start({ body: { purpose: 'link', password } });
      rememberAttempt(flow, { purpose: 'link', returnTo: SIGN_IN_METHODS_PATH });
      leavePage(url);
    },
    [start],
  );
  const disconnect = useCallback(
    async (password: string) => {
      const methods = await unlink({ body: { password } });
      queryClient.setQueryData(authMethodsControllerMethodsOptions().queryKey, methods);
    },
    [unlink, queryClient],
  );
  const forget = useCallback(() => {
    resetStart();
    resetUnlink();
    const cache = queryClient.getMutationCache();
    for (const mutationKey of [START_KEY, UNLINK_KEY]) {
      for (const entry of cache.findAll({ mutationKey })) cache.remove(entry);
    }
  }, [queryClient, resetStart, resetUnlink]);

  return { methods: query.data, query, connect, disconnect, forget };
}
