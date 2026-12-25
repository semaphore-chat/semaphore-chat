/**
 * Registering in the Lounge: one card (kit SingleColumn), on the public
 * settings' registration mode. Registering signs in;
 * when the account is made but that sign-in fails, the sign-in
 * screen says so instead of leaving the user on a form that would refuse a
 * second registration.
 */
import { type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert, Button, SingleColumn, Spinner, Stack } from '../../../kit';
import {
  usePublicSettingsState,
  type LoginLocationState,
  type RegisterOutcome,
} from '../../../data/auth';
import { RegisterForm } from './RegisterForm';
import { ProviderButton } from './ProviderButton';

export function RegisterScreen(): JSX.Element {
  const { settings, pending: settingsPending } = usePublicSettingsState();
  const navigate = useNavigate();

  // A failed settings request (an older server, an offline first visit) is
  // invite-only.
  const registrationMode = settings?.registrationMode ?? 'INVITE_ONLY';

  const backToSignIn = (
    <Stack gap="xs">
      <Button variant="text" onClick={() => navigate('/login')}>
        Already have an account? Sign in
      </Button>
    </Stack>
  );

  if (settingsPending) {
    return (
      <SingleColumn brand={settings?.name || undefined} title="Create an account">
        <Stack gap="md" align="start">
          <Spinner size="lg" label="Loading registration settings" />
        </Stack>
      </SingleColumn>
    );
  }

  const provider = settings?.oidc ?? null;
  const passwordSignIn = settings?.passwordSignIn !== false;

  if (registrationMode === 'CLOSED') {
    return (
      <SingleColumn brand={settings?.name || undefined} title="Registration is closed" footer={backToSignIn}>
        <Alert severity="info" announce={false}>
          Registration is closed on this server. Ask an administrator for an account.
        </Alert>
        {provider && <ProviderButton provider={provider} />}
      </SingleColumn>
    );
  }

  const handleRegistered = (outcome: RegisterOutcome) => {
    if (outcome === 'signedIn') {
      navigate('/');
    } else if (outcome === 'signInFailed') {
      navigate('/login', {
        replace: true,
        state: { notice: 'Account created. Sign in to continue.' } satisfies LoginLocationState,
      });
    }
  };

  return (
    <SingleColumn brand={settings?.name || undefined} title="Create an account" footer={backToSignIn}>
      {provider && <ProviderButton provider={provider} primary={!passwordSignIn} />}
      {passwordSignIn && (
        <RegisterForm
          codeField={registrationMode === 'OPEN' ? 'optional' : 'required'}
          onRegistered={handleRegistered}
        />
      )}
    </SingleColumn>
  );
}
