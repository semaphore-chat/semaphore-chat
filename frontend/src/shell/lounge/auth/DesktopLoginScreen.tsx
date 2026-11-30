/**
 * The browser half of "Sign in with browser" for the desktop app (#442), in the Lounge's look: one
 * card (kit SingleColumn) over data/desktopLogin's phase machine. The link's parameters, the approve
 * call, the code and the hand-over to the app's loopback listener are all headless; this screen only
 * renders the state. The account password is asked for again: a session alone can't approve a device.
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

/** Fixed copy per refusal: a server message is never shown. */
const REFUSAL_COPY: Record<DesktopLoginErrorKind, string> = {
  wrongPassword: "That password isn't right. Try again.",
  rateLimited: 'Too many attempts. Wait a minute, then try again.',
  sessionEnded:
    'Your session has ended. Sign in again, then start over from the desktop app.',
  network: "Couldn't reach the server. Check your connection and try again.",
  failed: "Couldn't approve the sign-in. Try again, or start over from the desktop app.",
};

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
  const { params, phase, password, setPassword, user, userLoading, pending, error, errorKind, approve, cancel, notMe, logoutLoading } =
    useDesktopLogin({ redirect, initialPhase, initialPassword });
  const settings = usePublicSettings();
  const brand = settings?.name || undefined;

  if (!params) {
    return (
      <SingleColumn brand={brand} title="This sign-in link doesn't work">
        <Text variant="body" tone="secondary" as="p">
          It&apos;s incomplete or damaged. In the Semaphore Chat desktop app, choose
          &ldquo;Sign in with browser&rdquo; again.
        </Text>
      </SingleColumn>
    );
  }

  if (phase === 'handing-over') {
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
          The desktop app wasn&apos;t signed in. You can close this tab.
        </Text>
      </SingleColumn>
    );
  }

  const who = user ? user.displayName || user.username : null;
  // Busy is the button's own loading state; it must not be `disabled`, or the kit shows no spinner.
  const ready = Boolean(password) && !userLoading && Boolean(user);

  const handleSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    void approve();
  };

  return (
    <SingleColumn
      brand={brand}
      title="Sign in to the desktop app?"
      lead={
        userLoading ? undefined : (
          // One text node, so a long unbroken username wraps inside the column.
          <span style={{ overflowWrap: 'anywhere' }}>
            The Semaphore Chat app on this computer will be signed in as{' '}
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
        Only continue if you just chose &ldquo;Sign in with browser&rdquo; in the desktop app
        yourself. Never continue from a link someone sent you.
      </Alert>
      {error && errorKind ? (
        <Alert severity="danger">{REFUSAL_COPY[errorKind]}</Alert>
      ) : null}
      <form method="post" onSubmit={handleSubmit}>
        <Stack gap="md">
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
          <Button
            type="submit"
            variant="primary"
            fullWidth
            loading={pending}
            disabled={!ready}
          >
            Sign in to the desktop app
          </Button>
        </Stack>
      </form>
    </SingleColumn>
  );
}
