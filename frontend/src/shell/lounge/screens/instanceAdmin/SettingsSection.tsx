/**
 * Instance admin > Settings (#848 C4): the instance's name and description, who may register, and the storage limits,
 * Reading needs `READ_INSTANCE_SETTINGS`, saving `UPDATE_INSTANCE_SETTINGS`; the server
 * validates the two storage values and its message is shown when it refuses.
 */
import { useState, type JSX } from 'react';
import { Alert, Button, SelectField, Stack, Text, TextField, useToasts } from '../../../../kit';
import {
  MAX_FILE_SIZE_MB,
  REGISTRATION_MODE_OPTIONS,
  draftFieldErrors,
  draftFromSettings,
  settingsChanges,
  useInstanceSettings,
  useSaveInstanceSettings,
  type InstanceSettingsDraft,
} from '../../../../data/adminSettings';
import type { AdminSettingsRights } from '../../../../data/instanceAdmin';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { AdminHeading, LoadError, LoadingRows, NoAccess } from './parts';

export function SettingsSection({ rights, onBack }: { rights: AdminSettingsRights; onBack: () => void }): JSX.Element {
  const { settings, query } = useInstanceSettings(rights.read);
  const { save, saving } = useSaveInstanceSettings();
  const toasts = useToasts();
  const [draft, setDraft] = useState<InstanceSettingsDraft | null>(null);
  const [initialisedFor, setInitialisedFor] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  // Start from what is saved, and again after a save refreshes it.
  const version = settings ? `${settings.updatedAt}` : null;
  if (settings && version !== initialisedFor) {
    setInitialisedFor(version);
    setDraft(draftFromSettings(settings));
  }

  if (!rights.read) return <NoAccess title="Settings" onBack={onBack} />;
  if (query.isPending) {
    return (
      <Stack gap="lg">
        <AdminHeading title="Settings" description="How the instance looks and who may join it." />
        <LoadingRows label="Loading instance settings" rows={4} />
      </Stack>
    );
  }
  if (query.isError && !settings) {
    return (
      <Stack gap="lg">
        <AdminHeading title="Settings" description="How the instance looks and who may join it." />
        <LoadError title="Settings" onRetry={() => void query.refetch()} />
      </Stack>
    );
  }
  if (settings === undefined || draft === null) {
    return (
      <Stack gap="lg">
        <AdminHeading title="Settings" description="How the instance looks and who may join it." />
        <LoadingRows label="Loading instance settings" rows={4} />
      </Stack>
    );
  }

  const errors = draftFieldErrors(draft);
  const changes = settingsChanges(draft, settings);
  const canSave = rights.write && changes > 0 && Object.keys(errors).length === 0 && !saving;
  const update = (patch: Partial<InstanceSettingsDraft>) => setDraft((was) => (was === null ? was : { ...was, ...patch }));

  const submit = async () => {
    setFailure(null);
    try {
      await save(draft);
      toasts.show({ id: 'admin-settings-saved', tone: 'positive', message: 'Instance settings saved' });
    } catch (error) {
      logger.error('Failed to save instance settings:', error);
      setFailure(getErrorMessage(error, "Couldn't save the settings. Try again."));
    }
  };

  return (
    <Stack gap="lg">
      <AdminHeading title="Settings" description="How the instance looks and who may join it." />
      <Stack gap="md">
        {failure !== null && <Alert severity="danger">{failure}</Alert>}
        <TextField
          label="Instance name"
          value={draft.name}
          onChange={(value) => update({ name: value })}
          error={errors.name}
          helper="Shown in the tab title and on the sign-in screen."
          disabled={!rights.write}
        />
        <TextField
          label="Description"
          value={draft.description}
          onChange={(value) => update({ description: value })}
          multiline
          rows={3}
          helper="A short line about this instance (optional)."
          disabled={!rights.write}
        />
        <Stack gap="xs">
          <SelectField
            label="Registration"
            value={draft.registrationMode}
            onChange={(value) => update({ registrationMode: value as InstanceSettingsDraft['registrationMode'] })}
            options={REGISTRATION_MODE_OPTIONS.map((mode) => ({ value: mode.value, label: mode.label }))}
            disabled={!rights.write}
          />
          <Text variant="small" tone="secondary">
            {REGISTRATION_MODE_OPTIONS.find((mode) => mode.value === draft.registrationMode)?.description}
          </Text>
        </Stack>
        <TextField
          label="Default storage quota (GB)"
          value={Number.isFinite(draft.defaultQuotaGb) ? String(draft.defaultQuotaGb) : ''}
          onChange={(value) => update({ defaultQuotaGb: value.trim() === '' ? Number.NaN : Number(value) })}
          error={errors.defaultQuotaGb}
          helper="What each new account may store."
          disabled={!rights.write}
        />
        <TextField
          label="Largest upload (MB)"
          value={Number.isFinite(draft.maxFileSizeMb) ? String(draft.maxFileSizeMb) : ''}
          onChange={(value) => update({ maxFileSizeMb: value.trim() === '' ? Number.NaN : Number(value) })}
          error={errors.maxFileSizeMb}
          helper={`The largest file that can be attached to a message, from 1 MB to ${MAX_FILE_SIZE_MB} MB.`}
          disabled={!rights.write}
        />
        <Stack gap="sm" direction="row" wrap>
          <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={!canSave}>
            Save changes
          </Button>
          {changes > 0 && (
            <Text tone="secondary">{`${changes} unsaved ${changes === 1 ? 'change' : 'changes'}`}</Text>
          )}
        </Stack>
      </Stack>
    </Stack>
  );
}
