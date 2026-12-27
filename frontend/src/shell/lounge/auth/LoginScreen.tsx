/**
 * Signing in in the Lounge: one card (kit SingleColumn), the server's name as the brand, the form
 * and what the server said. Everything the screen needs is headless (src/data/auth): the session
 * setup, the sign-out explanations and the shape of a failure.
 */
import { useEffect, useRef, useState, type FormEvent, type JSX } from 'react';
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { Alert, Button, PasswordField, SingleColumn, Spinner, Stack, TextField } from '../../../kit';
import {
  SIGN_OUT_MESSAGES,
  safeReturnTo,
  usePublicSettings,
  useSignIn,
  type AuthErrorKind,
  type LoginLocationState,
} from '../../../data/auth';
import { USE_A_CODE } from '../../../data/deviceLinkWords';
import { autoLaunchBlocked, blockAutoLaunch, useStartSignIn } from '../../../data/oidc';
import { isViaProvider, safeLoginReturnTo } from '../../../utils/desktopLogin';
import { loadLoungeRoot } from '../../loungeRootChunk';

const ERROR_MESSAGES: Record<AuthErrorKind, string> = {
  credentials: 'Wrong username or password.',
  passwordOff: 'Password sign-in is turned off on this server.',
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

  const provider = settings?.oidc ?? null;
  const passwordSignIn = settings?.passwordSignIn !== false;
  const { start, leaving, error: startError } = useStartSignIn(provider?.startUrl);
  const [search] = useSearchParams();
  const heldBack = search.get('autoLaunch') === '0' || signOutReason !== undefined || notice !== undefined;
  const wanted = provider !== null && (provider.autoLaunch || (returnTo !== null && isViaProvider(returnTo)));
  const [autoStarted, setAutoStarted] = useState(false);
  const decided = useRef(false);

  useEffect(() => {
    if (decided.current || settings === undefined) return;
    decided.current = true;
    if (heldBack) {
      // Also after a visit to another sign-in page and back, which forgets why.
      blockAutoLaunch();
      return;
    }
    // Blocked storage could not remember the attempt: then it would loop.
    if (!wanted || autoLaunchBlocked() || !blockAutoLaunch()) return;
    setAutoStarted(true);
    void start(returnTo ?? undefined);
  }, [settings, heldBack, wanted, start, returnTo]);

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    // The signed-in shell's chunk: loading it now means the first screen after signing in is ready.
    void loadLoungeRoot().catch(() => undefined);
    if (await submit(username, password)) {
      navigate(returnTo ?? '/', { replace: true });
    }
  };

  const registrationOpen = settings !== undefined && settings.registrationMode !== 'CLOSED';

  if (autoStarted && leaving) {
    return (
      <SingleColumn brand={settings?.name || undefined} title="Sign in">
        <Stack gap="md" align="start">
          <Spinner size="lg" label="Taking you to sign in" />
        </Stack>
      </SingleColumn>
    );
  }

  return (
    <SingleColumn
      brand={settings?.name || undefined}
      title="Sign in"
      footer={
        registrationOpen && passwordSignIn ? (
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
      {startError && <Alert severity="danger">{startError}</Alert>}
      {passwordSignIn && (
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
      )}
      {settings?.deviceLinkSignIn === true && (
        <Stack gap="xs">
          <Button
            variant="soft"
            size="lg"
            fullWidth
            onClick={() => navigate('/link', { state: returnTo ? { returnTo } : undefined })}
          >
            {USE_A_CODE}
          </Button>
        </Stack>
      )}
      {provider && (
        <Stack gap="xs">
          <Button
            variant={passwordSignIn ? 'soft' : 'primary'}
            fullWidth
            loading={leaving}
            onClick={() => void start(returnTo ?? undefined)}
          >
            {provider.buttonText}
          </Button>
        </Stack>
      )}
    </SingleColumn>
  );
}
