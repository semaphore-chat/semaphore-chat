/**
 * Instance admin > Sign-in: the provider settings an owner edits (`GET`/`PATCH instance/oidc`,
 * `POST instance/oidc/check`). The client secret goes in and never comes back, so the draft starts
 * without one and the request that carried it is dropped from the cache.
 *
 * Headless: no UI imports.
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  oidcSettingsControllerCheckMutation,
  oidcSettingsControllerGetOptions,
  oidcSettingsControllerUpdateMutation,
} from '../api-client/@tanstack/react-query.gen';
import type {
  ErrorResponseDto,
  OidcProviderCheckResponseDto,
  OidcSettingsResponseDto,
  UpdateOidcSettingsDto,
} from '../api-client/types.gen';
import { byMutation, byOperation } from '../utils/operationKey';

export interface OidcSettingsDraft {
  enabled: boolean;
  issuerUrl: string;
  clientId: string;
  /** Empty: the saved one stays. */
  clientSecret: string;
  scopes: string;
  buttonText: string;
  autoRegister: boolean;
  autoLaunch: boolean;
  adminClaim: string;
  publicUrl: string;
}

export function draftFromOidcSettings(settings: OidcSettingsResponseDto): OidcSettingsDraft {
  return {
    enabled: settings.enabled,
    issuerUrl: settings.issuerUrl,
    clientId: settings.clientId,
    clientSecret: '',
    scopes: settings.scopes,
    buttonText: settings.buttonText,
    autoRegister: settings.autoRegister,
    autoLaunch: settings.autoLaunch,
    adminClaim: settings.adminClaim ?? '',
    publicUrl: settings.publicUrl ?? '',
  };
}

/**
 * Pure: only what differs from what is saved. The server asks the provider whenever the issuer,
 * client id or secret is sent, so an unchanged one is left out.
 */
export function oidcSettingsChanges(draft: OidcSettingsDraft, settings: OidcSettingsResponseDto): UpdateOidcSettingsDto {
  const saved = draftFromOidcSettings(settings);
  const changes: Record<string, string | boolean> = {};
  for (const key of Object.keys(saved) as (keyof OidcSettingsDraft)[]) {
    const value = draft[key];
    const next = typeof value === 'string' && key !== 'clientSecret' ? value.trim() : value;
    if (next !== saved[key]) changes[key] = next;
  }
  return changes as UpdateOidcSettingsDto;
}

export function oidcDraftErrors(
  draft: OidcSettingsDraft,
  settings: OidcSettingsResponseDto,
): Partial<Record<keyof OidcSettingsDraft, string>> {
  const errors: Partial<Record<keyof OidcSettingsDraft, string>> = {};
  if (draft.buttonText.trim() === '') errors.buttonText = 'Give the button a text.';
  if (!draft.scopes.trim().split(/\s+/).includes('openid')) errors.scopes = 'The scope must include openid.';
  const newIssuer = draft.issuerUrl.trim() !== settings.issuerUrl;
  if (newIssuer && settings.hasClientSecret && draft.clientSecret === '') {
    errors.clientSecret = 'Enter the client secret again for a new issuer.';
  }
  return errors;
}

const PROVIDER_SETUP = ['issuerUrl', 'clientId', 'clientSecret', 'scopes', 'publicUrl'] as const;

/** Pure: the changes a sign-in depends on. With passwords off the server asks for them to be confirmed. */
export function changesProviderSetup(changes: UpdateOidcSettingsDto): boolean {
  return PROVIDER_SETUP.some((key) => changes[key] !== undefined);
}

const SAVE_KEY = byMutation('oidcSettingsControllerUpdate');

export function useOidcSettings(enabled: boolean): {
  settings: OidcSettingsResponseDto | undefined;
  query: UseQueryResult<OidcSettingsResponseDto, ErrorResponseDto>;
} {
  const query = useQuery({ ...oidcSettingsControllerGetOptions(), enabled });
  return { settings: query.data, query };
}

export function useSaveOidcSettings(): {
  /** Resolves with the settings as saved. Rejects with the server's refusal. */
  save(changes: UpdateOidcSettingsDto): Promise<OidcSettingsResponseDto>;
  saving: boolean;
} {
  const queryClient = useQueryClient();
  const { mutateAsync, isPending, reset } = useMutation({
    ...oidcSettingsControllerUpdateMutation(),
    mutationKey: SAVE_KEY,
  });
  const save = useCallback(
    async (changes: UpdateOidcSettingsDto) => {
      try {
        const saved = await mutateAsync({ body: changes });
        queryClient.setQueryData(oidcSettingsControllerGetOptions().queryKey, saved);
        for (const operation of [
          'instanceControllerGetPublicSettings',
          'authMethodsControllerMethods',
          'userControllerFindAllUsersAdmin',
        ] as const) {
          void queryClient.invalidateQueries({ queryKey: byOperation(operation) });
        }
        return saved;
      } finally {
        // The request holds the client secret.
        reset();
        for (const entry of queryClient.getMutationCache().findAll({ mutationKey: SAVE_KEY })) {
          queryClient.getMutationCache().remove(entry);
        }
      }
    },
    [mutateAsync, reset, queryClient],
  );
  return { save, saving: isPending };
}

/** "Check connection": discovery only. Nothing is saved and no credential is sent. */
export function useCheckProvider(): {
  check(issuerUrl: string): void;
  checking: boolean;
  result: OidcProviderCheckResponseDto | undefined;
  /** The request itself failed. */
  error: unknown;
  clear(): void;
} {
  const { mutate, isPending, data, error, reset } = useMutation(oidcSettingsControllerCheckMutation());
  const check = useCallback((issuerUrl: string) => mutate({ body: { issuerUrl: issuerUrl.trim() } }), [mutate]);
  return { check, checking: isPending, result: data, error, clear: reset };
}
