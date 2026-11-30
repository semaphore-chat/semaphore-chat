/**
 * Choosing a new password in the Lounge. The token comes from the reset link's
 * hash route (`/#/reset-password?token=…`), exactly as the classic page reads
 * it. A shape that cannot be a token sends nothing to the server; a token the
 * server refuses gets its one message, with a way to ask for a new link, while
 * a password it refuses by its rules says which and keeps the form.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { useNavigate, useSearchParams } from 'react-router-dom';
import { Alert, Button, PasswordField, SingleColumn, Stack } from '../../../kit';
import { isResetTokenShape, useResetPassword, validatePassword } from '../../../data/auth';
import { PasswordBlurGuard } from './PasswordBlurGuard';

const PASSWORD_HELPER = 'At least 8 characters.';

export function ResetPasswordScreen(): JSX.Element {
  const [searchParams] = useSearchParams();
  const token = searchParams.get('token') ?? '';
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [confirmError, setConfirmError] = useState<string | null>(null);
  const [changed, setChanged] = useState(false);
  const { submit, pending, error, message } = useResetPassword();
  const navigate = useNavigate();

  const requestNewLink = (
    <Stack gap="xs">
      <Button variant="text" onClick={() => navigate('/forgot-password', { replace: true })}>
        Request a new link
      </Button>
    </Stack>
  );

  if (!isResetTokenShape(token)) {
    return (
      <SingleColumn title="Reset password" footer={requestNewLink}>
        <Alert severity="danger" announce={false}>
          This reset link is invalid.
        </Alert>
      </SingleColumn>
    );
  }

  if (changed) {
    return (
      <SingleColumn title="Password changed">
        <Stack gap="md">
          <Alert severity="success" announce={false}>
            You can now sign in with your new password.
          </Alert>
          <Button variant="primary" fullWidth onClick={() => navigate('/login', { replace: true })}>
            Sign in
          </Button>
        </Stack>
      </SingleColumn>
    );
  }

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const nextPasswordError = validatePassword(password);
    const nextConfirmError = password !== confirm ? 'Passwords do not match.' : null;
    setPasswordError(nextPasswordError);
    setConfirmError(nextConfirmError);
    if (nextPasswordError || nextConfirmError) {
      return;
    }

    if (await submit(token, password)) {
      setChanged(true);
    }
  };

  return (
    <SingleColumn title="Reset password" footer={error === 'expired' ? requestNewLink : undefined}>
      {error && (
        <Alert severity="danger">
          {error === 'expired'
            ? 'This link has expired or was already used.'
            : (message ?? "Couldn't reset your password. Try again.")}
        </Alert>
      )}
      <form method="post" onSubmit={handleSubmit}>
        <Stack gap="md">
          <PasswordBlurGuard onLeave={() => setPasswordError(validatePassword(password))}>
            <PasswordField
              label="New password"
              autoComplete="new-password"
              name="newPassword"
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
              label="Confirm new password"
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
          <Button type="submit" variant="primary" fullWidth loading={pending}>
            Reset password
          </Button>
        </Stack>
      </form>
    </SingleColumn>
  );
}
