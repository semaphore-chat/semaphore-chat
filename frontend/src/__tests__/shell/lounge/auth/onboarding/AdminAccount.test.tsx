/**
 * The Lounge wizard's admin-account step: the shared username and password rules on
 * blur, the optional email, and Continue only advancing when every rule passes.
 */
import { describe, it, expect } from 'vitest';
import { screen } from '@testing-library/react';
import { AdminAccountStep } from '../../../../../shell/lounge/auth/onboarding/AdminAccount';
import { renderStep } from './stepHarness';

describe('AdminAccountStep', () => {
  it('checks the username when it is left', async () => {
    const { user } = renderStep(AdminAccountStep);
    await user.type(screen.getByLabelText('Admin username'), 'a');
    await user.click(screen.getByLabelText('Password'));
    expect(await screen.findByText('Username must be at least 2 characters.')).toBeInTheDocument();

    await user.clear(screen.getByLabelText('Admin username'));
    await user.type(screen.getByLabelText('Admin username'), 'bad name');
    await user.click(screen.getByLabelText('Password'));
    expect(
      await screen.findByText('Usernames can only contain letters, numbers, underscores, and hyphens.'),
    ).toBeInTheDocument();
  });

  it('checks the password when it is left', async () => {
    const { user } = renderStep(AdminAccountStep);
    await user.type(screen.getByLabelText('Password'), 'short');
    await user.click(screen.getByLabelText('Email address (optional)'));
    expect(await screen.findByText('Password must be at least 8 characters.')).toBeInTheDocument();
  });

  it('checks the email when it is left', async () => {
    const { user } = renderStep(AdminAccountStep);
    await user.type(screen.getByLabelText('Email address (optional)'), 'not-an-email');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByText('Please enter a valid email address.')).toBeInTheDocument();
  });

  it('says inline when the confirmation does not match', async () => {
    const { user } = renderStep(AdminAccountStep);
    await user.type(screen.getByLabelText('Password'), 'correct-horse');
    await user.type(screen.getByLabelText('Confirm password'), 'different-horse');
    // The field's reveal button is inside the field; the second tab leaves it.
    await user.tab();
    await user.tab();
    expect(await screen.findByText('Passwords do not match.')).toBeInTheDocument();
  });

  it('keeps the entered values and advances when every rule passes', async () => {
    const { user, onNext, onBack } = renderStep(AdminAccountStep);
    await user.type(screen.getByLabelText('Admin username'), 'admin');
    await user.type(screen.getByLabelText('Password'), 'correct-horse');
    await user.type(screen.getByLabelText('Confirm password'), 'correct-horse');
    await user.type(screen.getByLabelText('Email address (optional)'), 'admin@example.com');
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    expect(onNext).toHaveBeenCalledTimes(1);
    expect(onBack).not.toHaveBeenCalled();
    expect(screen.getByLabelText('Admin username')).toHaveValue('admin');
    expect(screen.getByLabelText('Email address (optional)')).toHaveValue('admin@example.com');
  });

  it('does not advance when a rule fails', async () => {
    const { user, onNext } = renderStep(AdminAccountStep);
    await user.type(screen.getByLabelText('Admin username'), 'admin');
    await user.type(screen.getByLabelText('Password'), 'short');
    await user.type(screen.getByLabelText('Confirm password'), 'short');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(onNext).not.toHaveBeenCalled();
  });

  it('submits with method post and the right autocomplete values', () => {
    renderStep(AdminAccountStep);
    const form = screen.getByRole('button', { name: 'Continue' }).closest('form');
    expect(form).toHaveAttribute('method', 'post');
    expect(screen.getByLabelText('Admin username')).toHaveAttribute('autocomplete', 'username');
    expect(screen.getByLabelText('Password')).toHaveAttribute('autocomplete', 'new-password');
    expect(screen.getByLabelText('Confirm password')).toHaveAttribute('autocomplete', 'new-password');
    expect(screen.getByLabelText('Email address (optional)')).toHaveAttribute('autocomplete', 'email');
  });

  it('goes back', async () => {
    const { user, onBack } = renderStep(AdminAccountStep);
    await user.click(screen.getByRole('button', { name: 'Back' }));
    expect(onBack).toHaveBeenCalledTimes(1);
  });
});
