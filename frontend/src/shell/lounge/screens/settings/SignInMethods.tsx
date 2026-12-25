/**
 * Settings > Sessions > "Sign-in methods", on a server with its own sign-in provider: the password,
 * the connection to the provider, and connecting or disconnecting it (both ask for the password).
 */
import { useEffect, useState, type FormEvent, type JSX } from 'react';
import { Alert, Button, Dialog, ListRow, PasswordField, Pill, Skeleton, Stack, Text, useToasts } from '../../../../kit';
import { usePublicSettings } from '../../../../data/auth';
import { goToServer } from '../../../../data/oidc';
import { SIGN_IN_METHODS_PATH, signInMethodErrorMessage, useSignInMethods } from '../../../../data/signInMethods';
import { logger } from '../../../../utils/logger';
import { getHttpStatus } from '../../../../utils/httpError';
import { SettingsGroup } from './parts';

type Asking = 'connect' | 'disconnect';

const DIALOG: Record<Asking, { title: string; description: string; confirm: string }> = {
  connect: {
    title: 'Connect your sign-in provider?',
    description: 'Enter your password. You then sign in at the provider and confirm the account to connect.',
    confirm: 'Continue',
  },
  disconnect: {
    title: 'Disconnect the sign-in provider?',
    description: 'Enter your password. You can still sign in with your username and password.',
    confirm: 'Disconnect',
  },
};

export function SignInMethods(): JSX.Element | null {
  const provider = usePublicSettings()?.oidc ?? null;
  const { methods, query, connect, disconnect, forget } = useSignInMethods(provider !== null);
  const toasts = useToasts();
  const [asking, setAsking] = useState<Asking | null>(null);
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  // Back from the provider can restore this page as it was left.
  useEffect(() => {
    const restored = (event: PageTransitionEvent) => {
      if (!event.persisted) return;
      setBusy(false);
      setAsking(null);
      setPassword('');
    };
    window.addEventListener('pageshow', restored);
    return () => window.removeEventListener('pageshow', restored);
  }, []);

  if (provider === null) return null;
  if (methods && methods.provider === null) return null;

  const close = () => {
    setAsking(null);
    setPassword('');
    setFailure(null);
    forget();
  };

  const ask = (kind: Asking) => {
    // The sign-in cookie only comes back to the server's own address.
    if (kind === 'connect' && goToServer(provider.startUrl, SIGN_IN_METHODS_PATH)) return;
    setAsking(kind);
  };

  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (asking === null || password === '' || busy) return;
    setBusy(true);
    setFailure(null);
    try {
      if (asking === 'connect') {
        // The page leaves for the provider: the dialog stays busy until it does.
        await connect(password);
        return;
      }
      await disconnect(password);
      toasts.show({ id: 'sign-in-methods', tone: 'positive', message: 'Sign-in provider disconnected' });
      close();
    } catch (error) {
      logger.error('Changing the sign-in connection failed:', getHttpStatus(error) ?? 'no status');
      setFailure(signInMethodErrorMessage(error));
      forget();
    }
    setBusy(false);
  };

  let body: JSX.Element;
  if (!methods) {
    body = query.isError ? (
      <Alert severity="danger" action={{ label: 'Try again', onClick: () => void query.refetch() }}>
        Couldn&apos;t load your sign-in methods.
      </Alert>
    ) : (
      <div role="status" aria-label="Loading sign-in methods">
        <Skeleton shape="text" lines={2} />
      </div>
    );
  } else {
    const { hasPassword, passwordSignIn } = methods;
    const linked = methods.provider?.linked === true;
    let note: string | null = null;
    if (linked && !passwordSignIn) {
      note = "Password sign-in is off on this server, so the provider can't be disconnected.";
    } else if (linked && !hasPassword) {
      note = 'You sign in only through the provider. To disconnect it, first ask an administrator to set a password for you.';
    } else if (!linked && !hasPassword) {
      note = 'To connect the provider, first ask an administrator to set a password for you.';
    }
    body = (
      <Stack gap="xs">
        <ListRow
          wrap
          primary="Password"
          secondary={
            !hasPassword ? 'This account has no password' : passwordSignIn ? 'Set' : 'Password sign-in is off on this server'
          }
        />
        <ListRow
          wrap
          primary="Sign-in provider"
          secondary={linked ? `Connected${methods.provider?.label ? ` as ${methods.provider.label}` : ''}` : 'Not connected'}
          trailing={linked ? <Pill tone="positive">Connected</Pill> : undefined}
          trailingLabel={linked ? 'connected' : undefined}
        />
        {note !== null && <Text tone="secondary">{note}</Text>}
        {hasPassword && (!linked || passwordSignIn) && (
          <Stack gap="sm" direction="row" wrap>
            <Button variant={linked ? 'soft' : 'primary'} onClick={() => ask(linked ? 'disconnect' : 'connect')}>
              {linked ? 'Disconnect' : 'Connect'}
            </Button>
          </Stack>
        )}
      </Stack>
    );
  }

  const dialog = DIALOG[asking ?? 'connect'];
  return (
    <SettingsGroup title="Sign-in methods">
      {body}
      <Dialog
        open={asking !== null}
        onClose={() => {
          if (!busy) close();
        }}
        title={dialog.title}
        description={dialog.description}
        actions={
          <>
            <Button variant="ghost" onClick={close} disabled={busy}>
              Cancel
            </Button>
            <Button
              variant={asking === 'disconnect' ? 'danger' : 'primary'}
              onClick={() => void submit()}
              loading={busy}
              disabled={password === ''}
            >
              {dialog.confirm}
            </Button>
          </>
        }
      >
        <form onSubmit={(event) => void submit(event)}>
          <Stack gap="md">
            {failure !== null && <Alert severity="danger">{failure}</Alert>}
            <PasswordField
              label="Password"
              value={password}
              onChange={setPassword}
              autoComplete="current-password"
              name="password"
              disabled={busy}
            />
          </Stack>
        </form>
      </Dialog>
    </SettingsGroup>
  );
}
