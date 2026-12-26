/**
 * Instance admin > Settings (#848 C4): the instance's name, description, registration mode and storage limits, as the
 * settings page edits them. Reading is `READ_INSTANCE_SETTINGS`, saving `UPDATE_INSTANCE_SETTINGS`
 * (`instance.controller.ts`).
 *
 * Headless: no UI imports.
 */
import { useCallback } from 'react';
import { useMutation, useQuery, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import {
  instanceControllerGetSettingsOptions,
  instanceControllerUpdateSettingsMutation,
} from '../api-client/@tanstack/react-query.gen';
import type { ErrorResponseDto, InstanceSettingsResponseDto, RegistrationMode } from '../api-client/types.gen';
import { byOperation } from '../utils/operationKey';

const GB = 1024 ** 3;
const MB = 1024 ** 2;

/** The highest "Max file size" the server takes, in MB (its `MAX_FILE_SIZE_BYTES`). */
export const MAX_FILE_SIZE_MB = 2047;

export function bytesToGb(bytes: number): number {
  return Number((bytes / GB).toFixed(2));
}

export function gbToBytes(gb: number): number {
  return Math.round(gb * GB);
}

export function bytesToMb(bytes: number): number {
  return Number((bytes / MB).toFixed(2));
}

export function mbToBytes(mb: number): number {
  return Math.round(mb * MB);
}

/** The registration modes, with what each one means (never the raw constant). */
export const REGISTRATION_MODE_OPTIONS: readonly { value: RegistrationMode; label: string; description: string }[] = [
  { value: 'OPEN', label: 'Open', description: 'Anyone can register.' },
  { value: 'INVITE_ONLY', label: 'Invite only', description: 'Registration needs an invite code.' },
  { value: 'CLOSED', label: 'Closed', description: 'Registration is disabled.' },
];

export interface InstanceSettingsDraft {
  name: string;
  description: string;
  registrationMode: RegistrationMode;
  defaultQuotaGb: number;
  maxFileSizeMb: number;
}

export function draftFromSettings(settings: InstanceSettingsResponseDto): InstanceSettingsDraft {
  return {
    name: settings.name,
    description: settings.description ?? '',
    registrationMode: settings.registrationMode,
    defaultQuotaGb: bytesToGb(settings.defaultStorageQuotaBytes),
    maxFileSizeMb: bytesToMb(settings.maxFileSizeBytes),
  };
}

/** Pure: how many fields differ from what is saved (the save button's state). */
export function settingsChanges(draft: InstanceSettingsDraft, settings: InstanceSettingsResponseDto): number {
  let changes = 0;
  if (draft.name !== settings.name) changes += 1;
  if (draft.description !== (settings.description ?? '')) changes += 1;
  if (draft.registrationMode !== settings.registrationMode) changes += 1;
  if (gbToBytes(draft.defaultQuotaGb) !== settings.defaultStorageQuotaBytes) changes += 1;
  if (mbToBytes(draft.maxFileSizeMb) !== settings.maxFileSizeBytes) changes += 1;
  return changes;
}

/** Pure: what the form says is wrong before the server sees it, or null. The server's own limits. */
export function draftFieldErrors(draft: InstanceSettingsDraft): Partial<Record<keyof InstanceSettingsDraft, string>> {
  const errors: Partial<Record<keyof InstanceSettingsDraft, string>> = {};
  if (draft.name.trim() === '') errors.name = 'Give the instance a name.';
  if (!Number.isFinite(draft.defaultQuotaGb) || draft.defaultQuotaGb < 1) {
    errors.defaultQuotaGb = 'At least 1 GB.';
  }
  if (!Number.isFinite(draft.maxFileSizeMb) || draft.maxFileSizeMb < 1 || draft.maxFileSizeMb > MAX_FILE_SIZE_MB) {
    errors.maxFileSizeMb = `Between 1 MB and ${MAX_FILE_SIZE_MB} MB.`;
  }
  return errors;
}

export function useInstanceSettings(enabled = true): {
  settings: InstanceSettingsResponseDto | undefined;
  query: UseQueryResult<InstanceSettingsResponseDto, ErrorResponseDto>;
} {
  const query = useQuery({ ...instanceControllerGetSettingsOptions(), enabled });
  return { settings: query.data, query };
}

export function useSaveInstanceSettings(): { save(draft: InstanceSettingsDraft): Promise<void>; saving: boolean } {
  const queryClient = useQueryClient();
  const mutation = useMutation({
    ...instanceControllerUpdateSettingsMutation(),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: byOperation('instanceControllerGetSettings') });
      void queryClient.invalidateQueries({ queryKey: byOperation('instanceControllerGetPublicSettings') });
    },
  });
  const { mutateAsync } = mutation;
  const save = useCallback(
    async (draft: InstanceSettingsDraft) => {
      await mutateAsync({
        body: {
          name: draft.name.trim(),
          description: draft.description.trim() || undefined,
          registrationMode: draft.registrationMode,
          defaultStorageQuotaBytes: gbToBytes(draft.defaultQuotaGb),
          maxFileSizeBytes: mbToBytes(draft.maxFileSizeMb),
        },
      });
    },
    [mutateAsync],
  );
  return { save, saving: mutation.isPending };
}

/** Instance admin > Sign-in: whether people may sign in another device with a code. Saved at once. */
export function useDeviceLinkSignInSetting(): {
  /** Undefined until known, or without the right to read the instance's settings. */
  enabled: boolean | undefined;
  set(enabled: boolean): Promise<void>;
  saving: boolean;
} {
  const queryClient = useQueryClient();
  const { settings } = useInstanceSettings();
  const { mutateAsync, isPending } = useMutation({
    ...instanceControllerUpdateSettingsMutation(),
    onSuccess: (saved) => {
      queryClient.setQueryData(instanceControllerGetSettingsOptions().queryKey, saved);
      void queryClient.invalidateQueries({ queryKey: byOperation('instanceControllerGetPublicSettings') });
    },
  });
  const set = useCallback(
    async (enabled: boolean) => {
      await mutateAsync({ body: { deviceLinkSignIn: enabled } });
    },
    [mutateAsync],
  );
  return { enabled: settings?.deviceLinkSignIn, set, saving: isPending };
}
