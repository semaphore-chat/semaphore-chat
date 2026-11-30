import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { PasswordField, type PasswordFieldProps } from '../../../kit';
import { renderWithKit } from '../../test-utils/renderWithKit';

function Controlled(props: Partial<PasswordFieldProps> = {}) {
  const [value, setValue] = useState('hunter22');
  return (
    <PasswordField
      label="Password"
      value={value}
      onChange={setValue}
      autoComplete="current-password"
      name="password"
      {...props}
    />
  );
}

function InForm() {
  const [value, setValue] = useState('hunter22');
  return (
    <form onSubmit={(event) => event.preventDefault()}>
      <PasswordField
        label="Password"
        value={value}
        onChange={setValue}
        autoComplete="current-password"
        name="password"
      />
      <button type="submit">Sign in</button>
    </form>
  );
}

describe('PasswordField', () => {
  it('hides the password until the toggle is pressed, then reveals it', async () => {
    const { user } = renderWithKit(<Controlled />);
    const input = screen.getByLabelText('Password');
    expect(input).toHaveAttribute('type', 'password');

    const show = screen.getByRole('button', { name: 'Show password' });
    expect(show).toHaveAttribute('aria-pressed', 'false');
    await user.click(show);

    expect(screen.getByLabelText('Password')).toHaveAttribute('type', 'text');
    // A toggle keeps its name; aria-pressed says whether the password is shown.
    const hide = screen.getByRole('button', { name: 'Show password' });
    expect(hide).toHaveAttribute('aria-pressed', 'true');
    expect(hide).toHaveAttribute('aria-controls', input.id);

    await user.click(hide);
    expect(screen.getByLabelText('Password')).toHaveAttribute('type', 'password');
  });

  it('keeps focus in the input when the reveal button is pressed', async () => {
    const { user } = renderWithKit(<Controlled />);
    const input = screen.getByLabelText('Password');
    const reveal = screen.getByRole('button', { name: 'Show password' });

    input.focus();
    // Prevented, so the browser never moves focus to the pressed button (Safari and Firefox on
    // macOS would not have focused it either, leaving PasswordBlurGuard a null relatedTarget).
    expect(fireEvent.mouseDown(reveal)).toBe(false);
    expect(document.activeElement).toBe(input);

    // The press still toggles, and so does the keyboard: Tab to the button, then Enter.
    await user.click(reveal);
    expect(screen.getByLabelText('Password')).toHaveAttribute('type', 'text');

    input.focus();
    await user.tab();
    expect(document.activeElement).toBe(reveal);
    await user.keyboard('{Enter}');
    expect(screen.getByLabelText('Password')).toHaveAttribute('type', 'password');
  });

  it('names the input it controls by the field id', () => {
    renderWithKit(<Controlled id="sign-in-password" />);
    const input = screen.getByLabelText('Password');
    expect(input).toHaveAttribute('id', 'sign-in-password');
    expect(screen.getByRole('button', { name: 'Show password' })).toHaveAttribute(
      'aria-controls',
      'sign-in-password',
    );
  });

  it('hides the password again when its form is submitted', async () => {
    const { user } = renderWithKit(<InForm />);
    await user.click(screen.getByRole('button', { name: 'Show password' }));
    expect(screen.getByLabelText('Password')).toHaveAttribute('type', 'text');

    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(screen.getByLabelText('Password')).toHaveAttribute('type', 'password');
    expect(screen.getByRole('button', { name: 'Show password' })).toHaveAttribute(
      'aria-pressed',
      'false',
    );
  });

  it('passes autoComplete and name through to the input', () => {
    renderWithKit(<Controlled autoComplete="new-password" name="new_password" />);
    const input = screen.getByLabelText('Password');
    expect(input).toHaveAttribute('autocomplete', 'new-password');
    expect(input).toHaveAttribute('name', 'new_password');
  });

  it('shows an error in place of the helper and passes disabled through', () => {
    renderWithKit(
      <Controlled helper="At least 12 characters" error="That password is not right" disabled />,
    );
    const input = screen.getByLabelText('Password');
    expect(input).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Show password' })).toBeDisabled();
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('That password is not right')).toBeInTheDocument();
    expect(screen.queryByText('At least 12 characters')).toBeNull();
  });

  it('removes its submit listener when it unmounts', async () => {
    const add = vi.spyOn(HTMLFormElement.prototype, 'addEventListener');
    const remove = vi.spyOn(HTMLFormElement.prototype, 'removeEventListener');
    const { unmount } = renderWithKit(<InForm />);

    const submits = add.mock.calls.filter(([type]) => type === 'submit');
    expect(submits).toHaveLength(1);
    const listener = submits[0][1];
    unmount();
    expect(remove).toHaveBeenCalledWith('submit', listener);

    add.mockRestore();
    remove.mockRestore();
  });
});
