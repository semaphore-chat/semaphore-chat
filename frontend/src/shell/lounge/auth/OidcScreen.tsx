/**
 * Back from the sign-in provider (`/#/oidc`): finishing the sign-in, the one-time choice between a
 * new account and an existing one, the yes for a link started in settings, or why it didn't work.
 * Everything that happens is data/oidc's.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { Alert, Button, PasswordField, SingleColumn, Spinner, Stack, Text, TextField } from '../../../kit';
import { usePublicSettings, validateUsername } from '../../../data/auth';
import { useOidcReturn, type OidcReturn, type OidcNewAccount } from '../../../data/oidc';

export function OidcScreen(): JSX.Element {
  const flow = useOidcReturn();
  const settings = usePublicSettings();
  const brand = settings?.name || undefined;
  const { state } = flow;

  if (state.step === 'working') {
    return (
      <SingleColumn brand={brand} title="Signing you in">
        <Stack gap="md" align="start">
          <Spinner size="lg" label="Signing you in" />
        </Stack>
      </SingleColumn>
    );
  }

  if (state.step === 'failed') {
    return (
      <SingleColumn brand={brand} title="Sign-in didn't work">
        <Alert severity="danger">{state.message}</Alert>
        <Button variant="primary" fullWidth onClick={flow.back}>
          {state.app ? 'Back to the app sign-in' : 'Back to sign in'}
        </Button>
      </SingleColumn>
    );
  }

  if (state.step === 'confirmLink') {
    return (
      <SingleColumn
        brand={brand}
        title="Connect this sign-in?"
        lead={
          // One text node each, so a long unbroken name wraps inside the column.
          <span style={{ overflowWrap: 'anywhere' }}>
            {`Connect ${state.label ?? 'this sign-in'} to your account${
              state.username ? ` @${state.username}` : ''
            }? Anyone who can use it will be able to sign in as you.`}
          </span>
        }
        footer={
          <Stack gap="xs">
            <Button variant="text" onClick={flow.back} disabled={flow.pending}>
              Cancel
            </Button>
          </Stack>
        }
      >
        {flow.error && <Alert severity="danger">{flow.error}</Alert>}
        <Button variant="primary" fullWidth loading={flow.pending} onClick={() => void flow.confirmLink()}>
          Connect
        </Button>
      </SingleColumn>
    );
  }

  return <AccountChoice brand={brand} account={state.account} flow={flow} />;
}

function AccountChoice({
  brand,
  account,
  flow,
}: {
  brand: string | undefined;
  account: OidcNewAccount;
  flow: OidcReturn;
}): JSX.Element {
  // Somebody with the same email probably has an account already: that form comes first.
  const [existing, setExisting] = useState(account.emailInUse);
  const linking = existing || !account.canCreate;
  const [username, setUsername] = useState(account.suggestedUsername);
  const [ownName, setOwnName] = useState('');
  const [password, setPassword] = useState('');
  const [usernameError, setUsernameError] = useState<string | null>(null);

  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (linking) {
      void flow.linkExisting(ownName, password);
      return;
    }
    const invalid = validateUsername(username);
    setUsernameError(invalid);
    if (!invalid) void flow.create(username);
  };

  const explanation = !account.canCreate
    ? "New accounts can't be made this way on this server. If you already have an account here, sign in to it once to connect it."
    : account.emailInUse && linking
      ? 'An account here already uses your email address. If it is yours, sign in to it once to connect it.'
      : linking
        ? 'Sign in to your account once to connect it.'
        : 'This is your first time signing in this way. Choose a username: it can’t be changed later.';

  return (
    <SingleColumn
      brand={brand}
      title={linking ? 'Connect your account' : 'Create your account'}
      lead={
        account.label ? (
          <span style={{ overflowWrap: 'anywhere' }}>{`Signed in as ${account.label}`}</span>
        ) : undefined
      }
      footer={
        <Stack gap="xs">
          {account.canCreate && (
            <Button variant="text" onClick={() => setExisting(!linking)} disabled={flow.pending}>
              {linking ? 'Create a new account instead' : 'I already have an account'}
            </Button>
          )}
          <Button variant="text" onClick={flow.back} disabled={flow.pending}>
            Cancel
          </Button>
        </Stack>
      }
    >
      <Text variant="body" tone="secondary" as="p">
        {explanation}
      </Text>
      {flow.error && !flow.usernameTaken && <Alert severity="danger">{flow.error}</Alert>}
      <form method="post" onSubmit={submit}>
        <Stack gap="md">
          {linking ? (
            <>
              <TextField
                label="Username"
                autoComplete="username"
                name="username"
                value={ownName}
                onChange={setOwnName}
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
            </>
          ) : (
            <TextField
              label="Username"
              autoComplete="off"
              name="newUsername"
              value={username}
              onChange={(value) => {
                setUsername(value);
                setUsernameError(null);
              }}
              error={usernameError ?? (flow.usernameTaken ? (flow.error ?? undefined) : undefined)}
              required
            />
          )}
          <Button type="submit" variant="primary" fullWidth loading={flow.pending}>
            {linking ? 'Connect and sign in' : 'Create account'}
          </Button>
        </Stack>
      </form>
    </SingleColumn>
  );
}
