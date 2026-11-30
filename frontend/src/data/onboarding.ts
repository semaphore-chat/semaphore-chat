/**
 * First-run onboarding for the Lounge's screen; mirrors the classic wizard
 * (components/Onboarding): the status query, where the setup token comes from, the draft
 * the wizard fills in, the rules its fields enforce, and the one submit that creates the
 * instance (then signs the new admin in, exactly as the classic CompletionStep does).
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  onboardingControllerGetStatusOptions,
  onboardingControllerGetStatusQueryKey,
  onboardingControllerSetupInstanceMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { OnboardingStatusDto, SetupInstanceDto } from '../api-client/types.gen';
import { getErrorMessage } from '../utils/format';
import { getHttpStatus } from '../utils/httpError';
import { logger } from '../utils/logger';
import { countedLength } from './auth';

/** The wizard's fields, as the classic OnboardingWizard holds them. */
export interface OnboardingDraft {
  adminUsername: string;
  adminPassword: string;
  /** UI only: the confirmation field, never sent. Kept in the draft so Back does not lose it. */
  adminPasswordConfirm: string;
  adminEmail: string;
  instanceName: string;
  instanceDescription: string;
  defaultCommunityName: string;
  createDefaultCommunity: boolean;
  setupToken: string;
  /**
   * The operator must paste the setup token from the backend log (the default,
   * REQUIRE_SETUP_TOKEN); the server never sends it.
   */
  setupTokenRequired: boolean;
}

/**
 * The setup token the wizard starts with, from the status: `''` when the operator
 * must paste one, the server's token when it sent one, or `null` when the server
 * neither requires nor sends one (the page's "setup token is missing" state).
 */
export function onboardingSetupToken(
  status: Pick<OnboardingStatusDto, 'setupTokenRequired' | 'setupToken'>,
): string | null {
  if (status.setupTokenRequired) return '';
  return status.setupToken ? status.setupToken : null;
}

/** The draft a fresh wizard starts from, with the classic defaults. */
export function createOnboardingDraft(
  setupToken: string,
  setupTokenRequired: boolean,
): OnboardingDraft {
  return {
    adminUsername: '',
    adminPassword: '',
    adminPasswordConfirm: '',
    adminEmail: '',
    instanceName: '',
    instanceDescription: '',
    defaultCommunityName: 'General',
    createDefaultCommunity: true,
    setupToken,
    setupTokenRequired,
  };
}

export interface OnboardingStatusState {
  status: OnboardingStatusDto | undefined;
  /** The first load: the page shows a spinner. */
  loading: boolean;
  /** The status request failed, or the data is unusable; the page offers Retry. */
  error: unknown | null;
  retry(): void;
  /** Asks the server again and resolves once the cache holds its answer. */
  refresh(): Promise<void>;
}

/** The instance's onboarding status, shared with the classic page through the query cache. */
export function useOnboardingStatus(): OnboardingStatusState {
  const queryClient = useQueryClient();
  const { data, isLoading, isError, error, refetch } = useQuery(
    onboardingControllerGetStatusOptions(),
  );
  return {
    status: data,
    loading: isLoading,
    error: isError ? error : null,
    retry: () => void refetch(),
    refresh: () =>
      queryClient.invalidateQueries({ queryKey: onboardingControllerGetStatusQueryKey() }),
  };
}

/** The email rule the wizard checks (the server's `@IsEmail()` is the authority). */
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

/** An optional email address, as a message for the field, or null when it passes. */
export function validateEmail(value: string): string | null {
  if (value && !EMAIL.test(value)) {
    return 'Please enter a valid email address.';
  }
  return null;
}

/** The server's `@MaxLength` for the instance name and the default community's name. */
const INSTANCE_NAME_MAX_LENGTH = 100;
/** The server's `@MaxLength` for the instance description. */
const INSTANCE_DESCRIPTION_MAX_LENGTH = 500;
/** The server's `@MaxLength` for the default community's name. */
const COMMUNITY_NAME_MAX_LENGTH = 100;

/** The instance name rule the wizard checks, as a message for the field. */
export function validateInstanceName(value: string): string | null {
  if (!value.trim()) return 'Instance name is required.';
  if (countedLength(value) > INSTANCE_NAME_MAX_LENGTH) {
    return `Instance name must be at most ${INSTANCE_NAME_MAX_LENGTH} characters.`;
  }
  return null;
}

/** The optional instance description's rule, as a message for the field, or null when it passes. */
export function validateInstanceDescription(value: string): string | null {
  if (countedLength(value) > INSTANCE_DESCRIPTION_MAX_LENGTH) {
    return `Instance description must be at most ${INSTANCE_DESCRIPTION_MAX_LENGTH} characters.`;
  }
  return null;
}

/** The first community's name, required only when the switch creates it. */
export function validateCommunityName(value: string, createDefaultCommunity: boolean): string | null {
  if (createDefaultCommunity && !value.trim()) {
    return 'Community name is required when creating a default community.';
  }
  if (countedLength(value) > COMMUNITY_NAME_MAX_LENGTH) {
    return `Community name must be at most ${COMMUNITY_NAME_MAX_LENGTH} characters.`;
  }
  return null;
}

/** What the server receives: the classic CompletionStep's body, with the token trimmed. */
export function setupInstanceBody(draft: OnboardingDraft): SetupInstanceDto {
  return {
    adminUsername: draft.adminUsername,
    adminPassword: draft.adminPassword,
    adminEmail: draft.adminEmail || undefined,
    instanceName: draft.instanceName,
    instanceDescription: draft.instanceDescription || undefined,
    defaultCommunityName: draft.defaultCommunityName || undefined,
    createDefaultCommunity: draft.createDefaultCommunity,
    setupToken: draft.setupToken.trim(),
  };
}

export interface SetupInstance {
  /** Creates the instance; true once the server accepted it. */
  submit(draft: OnboardingDraft): Promise<boolean>;
  /** The setup request itself is in flight (the classic button's spinner). */
  pending: boolean;
  /** The server's message for a refused setup, for the step's alert. */
  error: string | null;
}

/**
 * Creating the instance. The classic CompletionStep then signs its admin in
 * (`useSignIn` in data/auth) and shows the success step; this hook stays at the
 * one request the setup step owns.
 */
export function useSetupInstance(): SetupInstance {
  const { mutateAsync: setup, isPending, error } = useMutation(
    onboardingControllerSetupInstanceMutation(),
  );

  const submit = useCallback(
    async (draft: OnboardingDraft): Promise<boolean> => {
      try {
        const result = await setup({ body: setupInstanceBody(draft) });
        return result.success;
      } catch (err) {
        // Never the credentials or the setup token: the status is all the log needs.
        logger.error('Setup failed:', getHttpStatus(err) ?? 'no status');
        return false;
      }
    },
    [setup],
  );

  return {
    submit,
    pending: isPending,
    error: error ? getErrorMessage(error, 'An unexpected error occurred. Please try again.') : null,
  };
}
