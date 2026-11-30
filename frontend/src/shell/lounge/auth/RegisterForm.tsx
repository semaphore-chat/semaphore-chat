/**
 * The registration form both auth screens use: the Lounge's Register screen
 * (where the invite code is a field, required or optional) and the invite
 * screen (where the code is already in the link and is never shown). It owns
 * the fields, their rules, the request and the server's refusal; the screen
 * decides where the outcome leads.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { Alert, Button, PasswordField, Stack, TextField } from '../../../kit';
import {
  useRegister,
  validatePassword,
  validateUsername,
  type RegisterOutcome,
} from '../../../data/auth';
import { PasswordBlurGuard } from './PasswordBlurGuard';

const PASSWORD_HELPER = 'At least 8 characters.';

/** How the invite code is asked for: as a required field, an optional one, or not at all. */
export type RegisterCodeField = 'required' | 'optional';

export interface RegisterFormProps {
  /** The invite code to send. Shown as a field when `codeField` is set, otherwise sent as it is. */
  code?: string;
  /** Show the invite code field, required or optional. Omit when the page already has the code. */
  codeField?: RegisterCodeField;
  submitLabel?: string;
  onRegistered(outcome: RegisterOutcome): void;
}

export function RegisterForm({
  code,
  codeField,
  submitLabel = 'Register',
  onRegistered,
}: RegisterFormProps): JSX.Element {
  const [username, setUsername] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [enteredCode, setEnteredCode] = useState('');
  const [usernameError, setUsernameError] = useState<string | null>(null);
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [confirmError, setConfirmError] = useState<string | null>(null);
  const { submit, pending, error } = useRegister();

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

    onRegistered(
      await submit({
        username,
        email,
        password,
        code: codeField ? enteredCode : code,
      }),
    );
  };

  return (
    <>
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
          {codeField && (
            <TextField
              label={codeField === 'required' ? 'Invite code' : 'Invite code (optional)'}
              name="code"
              value={enteredCode}
              onChange={setEnteredCode}
              helper={codeField === 'required' ? 'Ask a member for an invite.' : undefined}
              required={codeField === 'required'}
            />
          )}
          <Button type="submit" variant="primary" fullWidth loading={pending}>
            {submitLabel}
          </Button>
        </Stack>
      </form>
    </>
  );
}
