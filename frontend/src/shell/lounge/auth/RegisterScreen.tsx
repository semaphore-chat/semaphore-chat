/**
 * Registering in the Lounge: one card (kit SingleColumn), on the public
 * settings' registration mode. Registering signs in exactly as the classic
 * page does; when the account is made but that sign-in fails, the sign-in
 * screen says so instead of leaving the user on a form that would refuse a
 * second registration.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert, Button, PasswordField, SingleColumn, Spinner, Stack, TextField } from '../../../kit';
import {
  usePublicSettingsState,
  useRegister,
  validatePassword,
  validateUsername,
  type LoginLocationState,
} from '../../../data/auth';
import { PasswordBlurGuard } from './PasswordBlurGuard';

const PASSWORD_HELPER = 'At least 8 characters.';

export function RegisterScreen(): JSX.Element {
  const [username, setUsername] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [code, setCode] = useState('');
  const [usernameError, setUsernameError] = useState<string | null>(null);
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [confirmError, setConfirmError] = useState<string | null>(null);
  const { submit, pending, error } = useRegister();
  const { settings, pending: settingsPending } = usePublicSettingsState();
  const navigate = useNavigate();

  // A failed settings request (an older server, an offline first visit) is
  // invite-only, exactly as the classic page treats it.
  const registrationMode = settings?.registrationMode ?? 'INVITE_ONLY';
  const codeRequired = registrationMode !== 'OPEN';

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

  if (registrationMode === 'CLOSED') {
    return (
      <SingleColumn brand={settings?.name || undefined} title="Registration is closed" footer={backToSignIn}>
        <Alert severity="info" announce={false}>
          Registration is closed on this server. Ask an administrator for an account.
        </Alert>
      </SingleColumn>
    );
  }

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const nextUsernameError = validateUsername(username);
    const nextPasswordError = validatePassword(password);
    const nextConfirmError = password !== confirm ? 'Passwords do not match.' : null;
    setUsernameError(nextUsernameError);
    setPasswordError(nextPasswordError);
    setConfirmError(nextConfirmError);
    if (nextUsernameError || nextPasswordError || nextConfirmError) {
      return;
    }

    const outcome = await submit({ username, email, password, code });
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
      {error && <Alert severity="danger">{error}</Alert>}
      <form method="post" onSubmit={handleSubmit}>
        <Stack gap="md">
          <TextField
            label="Username"
            autoComplete="username"
            name="username"
            value={username}
            onChange={(value) => {
              setUsername(value);
              setUsernameError(null);
            }}
            onBlur={() => setUsernameError(validateUsername(username))}
            error={usernameError ?? undefined}
            required
          />
          <TextField
            label="Email"
            type="email"
            autoComplete="email"
            name="email"
            value={email}
            onChange={setEmail}
            required
          />
          <PasswordBlurGuard onLeave={() => setPasswordError(validatePassword(password))}>
            <PasswordField
              label="Password"
              autoComplete="new-password"
              name="password"
              value={password}
              onChange={(value) => {
                setPassword(value);
                setPasswordError(null);
                setConfirmError(null);
              }}
              error={passwordError ?? undefined}
              helper={PASSWORD_HELPER}
              required
            />
          </PasswordBlurGuard>
          <PasswordBlurGuard
            onLeave={() => setConfirmError(password !== confirm ? 'Passwords do not match.' : null)}
          >
            <PasswordField
              label="Confirm password"
              autoComplete="new-password"
              name="confirmPassword"
              value={confirm}
              onChange={(value) => {
                setConfirm(value);
                setConfirmError(null);
              }}
              error={confirmError ?? undefined}
              required
            />
          </PasswordBlurGuard>
          <TextField
            label={codeRequired ? 'Invite code' : 'Invite code (optional)'}
            name="code"
            value={code}
            onChange={setCode}
            helper={codeRequired ? 'Ask a member for an invite.' : undefined}
            required={codeRequired}
          />
          <Button type="submit" variant="primary" fullWidth loading={pending}>
            Register
          </Button>
        </Stack>
      </form>
    </SingleColumn>
  );
}
