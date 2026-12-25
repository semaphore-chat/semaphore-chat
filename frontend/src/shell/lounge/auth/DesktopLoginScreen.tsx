/**
 * The browser half of "Sign in with browser" for the native apps (#442, #1170), in the Lounge's look:
 * one card (kit SingleColumn) over data/desktopLogin's phase machine. The link's parameters, the
 * approve call, the code and the hand-over to the app (the desktop app's loopback listener, or the
 * Android app's package) are all headless; this screen only renders the state and names the app the
 * link is for. A session alone can't approve a device: the password is asked for again, or (with a
 * sign-in provider) the person signs in there again.
 */
import type { FormEvent, JSX } from 'react';
import {
  Alert,
  Button,
  PasswordField,
  SingleColumn,
  Spinner,
  Stack,
  Text,
} from '../../../kit';
import { useDesktopLogin, type DesktopLoginErrorKind, type DesktopLoginPhase } from '../../../data/desktopLogin';
import { usePublicSettings } from '../../../data/auth';
import { desktopLoginWords } from '../../../utils/desktopLogin';

/** Fixed copy per refusal, for the app the link is for: a server message is never shown. */
function refusalCopy(kind: DesktopLoginErrorKind, app: string): string {
  switch (kind) {
    case 'wrongPassword':
      return "That password isn't right. Try again.";
    case 'rateLimited':
      return 'Too many attempts. Wait a minute, then try again.';
    case 'sessionEnded':
      return `Your session has ended. Sign in again, then start over from the ${app}.`;
    case 'network':
      return "Couldn't reach the server. Check your connection and try again.";
    case 'providerExpired':
      return 'That check has expired. Sign in again to approve the app.';
    case 'providerNotLinked':
      return "That isn't the sign-in connected to this account. Sign in there as yourself, then try again.";
    case 'providerNotFresh':
      return "The sign-in provider didn't ask you to sign in again, so it can't approve the app. Ask an administrator.";
    case 'providerOff':
      return `Signing in that way has been turned off. Start over from the ${app}.`;
    case 'noPassword':
      return 'This account has no password. Ask an administrator to set one.';
    case 'passwordOff':
      return `Password sign-in is turned off on this server. Start over from the ${app}.`;
    case 'failed':
      return `Couldn't approve the sign-in. Try again, or start over from the ${app}.`;
  }
}

export interface DesktopLoginScreenProps {
  /** Sends the browser to the app's loopback listener. A seam for tests and stories. */
  redirect?: (url: string) => void;
  /** Start in another state (stories). */
  initialPhase?: DesktopLoginPhase;
  /** Start with the password filled in (stories). */
  initialPassword?: string;
}

export function DesktopLoginScreen({
  redirect,
  initialPhase,
  initialPassword,
}: DesktopLoginScreenProps = {}): JSX.Element {
  const {
    params,
    phase,
    password,
    setPassword,
    user,
    userLoading,
    pending,
    error,
    errorKind,
    approve,
    cancel,
    notMe,
    logoutLoading,
    canReturnToApp,
    returnToApp,
    proof,
  } = useDesktopLogin({ redirect, initialPhase, initialPassword });
  const settings = usePublicSettings();
  const brand = settings?.name || undefined;

  if (!params) {
    return (
      <SingleColumn brand={brand} title="This sign-in link doesn't work">
        <Text variant="body" tone="secondary" as="p">
          It&apos;s incomplete or damaged. In the Semaphore Chat app, choose
          &ldquo;Sign in with browser&rdquo; again.
        </Text>
      </SingleColumn>
    );
  }

  const words = desktopLoginWords(params.app);

  if (phase === 'handing-over') {
    if (params.app === 'android') {
      return (
        <SingleColumn brand={brand} title="Return to the app">
          <Text variant="body" tone="secondary" as="p">
            Semaphore Chat is finishing signing you in. If the app didn&apos;t open, tap Return to
            the app.
          </Text>
          {canReturnToApp && (
            <Button variant="primary" fullWidth onClick={returnToApp}>
              Return to the app
            </Button>
          )}
        </SingleColumn>
      );
    }
    return (
      <SingleColumn brand={brand} title="Return to the desktop app">
        <Text variant="body" tone="secondary" as="p">
          Semaphore Chat is finishing signing you in. If nothing happens, make sure the app is
          still open and try &ldquo;Sign in with browser&rdquo; again.
        </Text>
      </SingleColumn>
    );
  }

  if (phase === 'cancelled') {
    return (
      <SingleColumn brand={brand} title="Sign-in cancelled">
        <Text variant="body" tone="secondary" as="p">
          {params.app === 'android'
            ? "The Android app wasn't signed in. You can go back to the app."
            : "The desktop app wasn't signed in. You can close this tab."}
        </Text>
      </SingleColumn>
    );
  }

  const who = user ? user.displayName || user.username : null;
  // Busy is the button's own loading state; it must not be `disabled`, or the kit shows no spinner.
  const ready = (proof.confirmed || Boolean(password)) && !userLoading && Boolean(user);
  const checking = !userLoading && proof.loading;
  const form = !checking && (proof.confirmed || proof.password);
  const stuck = !userLoading && !checking && !form && !proof.providerButton;

  if (proof.leaving) {
    return (
      <SingleColumn brand={brand} title={`Sign in to the ${words.app}?`}>
        <Stack gap="md" align="start">
          <Spinner size="lg" label="Taking you to sign in again" />
        </Stack>
      </SingleColumn>
    );
  }

  const handleSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    void approve();
  };

  return (
    <SingleColumn
      brand={brand}
      title={`Sign in to the ${words.app}?`}
      lead={
        userLoading ? undefined : (
          // One text node, so a long unbroken username wraps inside the column.
          <span style={{ overflowWrap: 'anywhere' }}>
            The Semaphore Chat app on this {words.device} will be signed in as{' '}
            <Text variant="bodyStrong" as="span">
              {who}
            </Text>
            {user && user.displayName && user.displayName !== user.username && (
              <> (@{user.username})</>
            )}
            .
          </span>
        )
      }
      footer={
        <Stack gap="xs">
          <Button variant="text" onClick={cancel} disabled={pending}>
            Cancel
          </Button>
          <Button variant="text" onClick={notMe} disabled={logoutLoading || pending}>
            Not you? Switch account
          </Button>
        </Stack>
      }
    >
      {userLoading && (
        <Stack gap="md" align="start">
          <Spinner size="lg" label="Loading your account" />
        </Stack>
      )}
      <Alert severity="warning" announce={false}>
        Only continue if you just chose &ldquo;Sign in with browser&rdquo; in the {words.app}{' '}
        yourself. Never continue from a link someone sent you.
      </Alert>
      {error && errorKind ? (
        <Alert severity="danger">{refusalCopy(errorKind, words.app)}</Alert>
      ) : null}
      {proof.error && <Alert severity="danger">{proof.error}</Alert>}
      {checking && (
        <Stack gap="md" align="start">
          <Spinner size="lg" label="Loading your account" />
        </Stack>
      )}
      {stuck && (
        <Alert severity="info" announce={false}>
          {proof.passwordOff
            ? "Password sign-in is turned off and this account isn't connected to a sign-in provider. Sign out, then sign in through the provider to connect it."
            : "This account has no password and isn't connected to a sign-in provider. Ask an administrator to set a password."}
        </Alert>
      )}
      {form && (
        <form method="post" onSubmit={handleSubmit}>
          <Stack gap="md">
            {proof.password && (
              <>
                {/* For password managers: which account the password belongs to */}
                <input
                  type="text"
                  name="username"
                  autoComplete="username"
                  value={user?.username ?? ''}
                  readOnly
                  hidden
                />
                <PasswordField
                  label="Password"
                  autoComplete="current-password"
                  name="password"
                  value={password}
                  onChange={setPassword}
                  disabled={pending}
                />
              </>
            )}
            <Button type="submit" variant="primary" fullWidth loading={pending} disabled={!ready}>
              Sign in to the {words.app}
            </Button>
          </Stack>
        </form>
      )}
      {proof.providerButton && (
        <Stack gap="xs">
          <Button
            variant={proof.password ? 'soft' : 'primary'}
            fullWidth
            disabled={pending}
            onClick={() => void proof.confirmAtProvider()}
          >
            {proof.providerButton}
          </Button>
        </Stack>
      )}
    </SingleColumn>
  );
}
