/**
 * Asking for a password reset link in the Lounge. The card says "Check your
 * email" whatever the server answered about the address, so nobody can tell
 * which emails have accounts; only a throttled or failed request says so.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert, Button, SingleColumn, Stack, TextField } from '../../../kit';
import { useForgotPassword, usePublicSettingsState } from '../../../data/auth';

const ERROR_MESSAGES = {
  rateLimited: 'Too many requests. Try again later.',
  failed: 'Something went wrong. Try again.',
} as const;

export function ForgotPasswordScreen(): JSX.Element {
  const [email, setEmail] = useState('');
  const [sent, setSent] = useState(false);
  const { submit, pending, error } = useForgotPassword();
  const { settings } = usePublicSettingsState();
  const navigate = useNavigate();

  const backToSignIn = (
    <Stack gap="xs">
      <Button variant="text" onClick={() => navigate('/login')}>
        Back to sign in
      </Button>
    </Stack>
  );

  if (settings?.passwordResetEnabled === false) {
    return (
      <SingleColumn brand={settings?.name || undefined} title="Forgot your password?" footer={backToSignIn}>
        <Alert severity="info" announce={false}>
          Password reset isn't set up on this server. Ask an admin.
        </Alert>
      </SingleColumn>
    );
  }

  if (sent) {
    return (
      <SingleColumn brand={settings?.name || undefined} title="Check your email" footer={backToSignIn}>
        <Alert severity="success" announce={false}>
          If an account with that email exists, we've sent a reset link.
        </Alert>
      </SingleColumn>
    );
  }

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (await submit(email)) {
      setSent(true);
    }
  };

  return (
    <SingleColumn
      brand={settings?.name || undefined}
      title="Forgot your password?"
      lead="Enter your account email and we'll send you a link to reset your password."
      footer={backToSignIn}
    >
      {error && <Alert severity="danger">{ERROR_MESSAGES[error]}</Alert>}
      <form method="post" onSubmit={handleSubmit}>
        <Stack gap="md">
          <TextField
            label="Email"
            type="email"
            autoComplete="email"
            name="email"
            value={email}
            onChange={setEmail}
            required
          />
          <Button type="submit" variant="primary" fullWidth loading={pending}>
            Send reset link
          </Button>
        </Stack>
      </form>
    </SingleColumn>
  );
}
