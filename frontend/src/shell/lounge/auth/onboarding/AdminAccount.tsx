/**
 * The wizard's admin account step: the classic AdminSetupStep's fields and rules.
 * The username and password rules are the shared ones the server enforces; the
 * email is optional, as it is there.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { Alert, PasswordField, Stack, Text, TextField } from '../../../../kit';
import { validatePassword, validateUsername } from '../../../../data/auth';
import { validateEmail } from '../../../../data/onboarding';
import { PasswordBlurGuard } from '../PasswordBlurGuard';
import { StepActions } from './StepActions';
import type { OnboardingStepProps } from './types';

export function AdminAccountStep({ draft, update, onNext, onBack }: OnboardingStepProps): JSX.Element {
  const [usernameError, setUsernameError] = useState<string | null>(null);
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [confirmError, setConfirmError] = useState<string | null>(null);
  const [emailError, setEmailError] = useState<string | null>(null);

  const handleSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const nextUsernameError = validateUsername(draft.adminUsername);
    const nextPasswordError = validatePassword(draft.adminPassword);
    const nextConfirmError =
      draft.adminPassword !== draft.adminPasswordConfirm ? 'Passwords do not match.' : null;
    const nextEmailError = validateEmail(draft.adminEmail);
    setUsernameError(nextUsernameError);
    setPasswordError(nextPasswordError);
    setConfirmError(nextConfirmError);
    setEmailError(nextEmailError);
    if (!nextUsernameError && !nextPasswordError && !nextConfirmError && !nextEmailError) {
      onNext();
    }
  };

  return (
    <form method="post" onSubmit={handleSubmit}>
      <Stack gap="lg">
        <Stack gap="sm">
          <Text variant="section" as="h2">
            Create your admin account
          </Text>
          <Text variant="body" tone="secondary" as="p">
            This account will have full administrative privileges on your Semaphore Chat instance.
          </Text>
        </Stack>

        <Alert severity="info" title="Administrator privileges" announce={false}>
          This account will be able to manage all communities, users, and instance settings.
          Choose your credentials carefully.
        </Alert>

        <Stack gap="md">
          <TextField
            label="Admin username"
            autoComplete="username"
            name="adminUsername"
            value={draft.adminUsername}
            onChange={(value) => {
              update({ adminUsername: value });
              setUsernameError(null);
            }}
            onBlur={() => setUsernameError(validateUsername(draft.adminUsername))}
            error={usernameError ?? undefined}
            helper="This will be your login username"
            required
          />
          <PasswordBlurGuard onLeave={() => setPasswordError(validatePassword(draft.adminPassword))}>
            <PasswordField
              label="Password"
              autoComplete="new-password"
              name="adminPassword"
              value={draft.adminPassword}
              onChange={(value) => {
                update({ adminPassword: value });
                setPasswordError(null);
                setConfirmError(null);
              }}
              error={passwordError ?? undefined}
              helper="Use a strong password to secure your account"
              required
            />
          </PasswordBlurGuard>
          <PasswordBlurGuard
            onLeave={() =>
              setConfirmError(
                draft.adminPassword !== draft.adminPasswordConfirm ? 'Passwords do not match.' : null,
              )
            }
          >
            <PasswordField
              label="Confirm password"
              autoComplete="new-password"
              name="confirmPassword"
              value={draft.adminPasswordConfirm}
              onChange={(value) => {
                update({ adminPasswordConfirm: value });
                setConfirmError(null);
              }}
              error={confirmError ?? undefined}
              required
            />
          </PasswordBlurGuard>
          <TextField
            label="Email address (optional)"
            type="email"
            autoComplete="email"
            name="adminEmail"
            value={draft.adminEmail}
            onChange={(value) => {
              update({ adminEmail: value });
              setEmailError(null);
            }}
            onBlur={() => setEmailError(validateEmail(draft.adminEmail))}
            error={emailError ?? undefined}
            helper="For password recovery and notifications"
          />
        </Stack>

        <StepActions onBack={onBack} />
      </Stack>
    </form>
  );
}
