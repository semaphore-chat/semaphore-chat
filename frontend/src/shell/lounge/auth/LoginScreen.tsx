/**
 * Signing in in the Lounge: one card (kit SingleColumn), the server's name as the brand, the form
 * and what the server said. Everything the screen needs is headless (src/data/auth): the session
 * setup, the sign-out explanations and the shape of a failure.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { Alert, Button, PasswordField, SingleColumn, Stack, TextField } from '../../../kit';
import {
  SIGN_OUT_MESSAGES,
  safeReturnTo,
  usePublicSettings,
  useSignIn,
  type AuthErrorKind,
  type LoginLocationState,
} from '../../../data/auth';
import { safeLoginReturnTo } from '../../../utils/desktopLogin';
import { loadLoungeRoot } from '../../loungeRootChunk';

const ERROR_MESSAGES: Record<AuthErrorKind, string> = {
  credentials: 'Wrong username or password.',
  rateLimited: 'Too many attempts. Wait a few minutes and try again.',
  network: "Couldn't reach the server. Try again.",
  server: "Couldn't reach the server. Try again.",
};

export function LoginScreen(): JSX.Element {
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const { submit, pending, error } = useSignIn();
  const settings = usePublicSettings();
  const navigate = useNavigate();
  const state = useLocation().state as LoginLocationState | null;
  const signOutReason = state?.signOutReason;
  const signOutMessage = signOutReason ? SIGN_OUT_MESSAGES[signOutReason] : undefined;
  const notice = state?.notice;
  const returnTo = safeLoginReturnTo(state?.returnTo) ?? safeReturnTo(state?.returnTo);

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    // The signed-in shell's chunk: loading it now means the first screen after signing in is ready.
    void loadLoungeRoot().catch(() => undefined);
    if (await submit(username, password)) {
      navigate(returnTo ?? '/', { replace: true });
    }
  };

  const registrationOpen = settings !== undefined && settings.registrationMode !== 'CLOSED';

  return (
    <SingleColumn
      brand={settings?.name || undefined}
      title="Sign in"
      footer={
        registrationOpen ? (
          // A column of its own: the button spans the card and centres its text, like "Forgot your password?".
          <Stack gap="xs">
            <Button variant="text" onClick={() => navigate('/register')}>
              Need an account? Register
            </Button>
          </Stack>
        ) : undefined
      }
    >
      {signOutMessage && (
        <Alert severity="info" announce={false}>
          {signOutMessage}
        </Alert>
      )}
      {notice && (
        <Alert severity="info" announce={false}>
          {notice}
        </Alert>
      )}
      {error && <Alert severity="danger">{ERROR_MESSAGES[error]}</Alert>}
      <form method="post" onSubmit={handleSubmit}>
        <Stack gap="md">
          <TextField
            label="Username"
            autoComplete="username"
            name="username"
            value={username}
            onChange={setUsername}
            required
          />
          <PasswordField
            label="Password"
            autoComplete="current-password"
            name="password"
            value={password}
            onChange={setPassword}
            required
          />
          <Button type="submit" variant="primary" fullWidth loading={pending}>
            Sign in
          </Button>
          {settings?.passwordResetEnabled && (
            <Button variant="text" onClick={() => navigate('/forgot-password')}>
              Forgot your password?
            </Button>
          )}
        </Stack>
      </form>
    </SingleColumn>
  );
}
