/**
 * The Lounge wizard's instance step: a required name, an optional description, and
 * Continue advancing only with a name.
 */
import { describe, it, expect } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { InstanceStep } from '../../../../../shell/lounge/auth/onboarding/Instance';
import { renderStep } from './stepHarness';

describe('InstanceStep', () => {
  it('requires an instance name', async () => {
    const { user, onNext } = renderStep(InstanceStep);
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByText('Instance name is required.')).toBeInTheDocument();
    expect(onNext).not.toHaveBeenCalled();
  });

  it('checks the name when it is left', async () => {
    const { user } = renderStep(InstanceStep);
    await user.click(screen.getByLabelText('Instance name'));
    await user.tab();
    expect(await screen.findByText('Instance name is required.')).toBeInTheDocument();
  });

  it('refuses a name longer than the server allows on submit', async () => {
    const { user, onNext } = renderStep(InstanceStep);
    fireEvent.change(screen.getByLabelText('Instance name'), {
      target: { value: 'a'.repeat(101) },
    });
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    expect(
      await screen.findByText('Instance name must be at most 100 characters.'),
    ).toBeInTheDocument();
    expect(onNext).not.toHaveBeenCalled();
  });

  it('checks the description length when it is left', async () => {
    const { user } = renderStep(InstanceStep);
    await user.click(screen.getByLabelText('Instance description (optional)'));
    fireEvent.change(screen.getByLabelText('Instance description (optional)'), {
      target: { value: 'a'.repeat(501) },
    });
    await user.tab();

    expect(
      await screen.findByText('Instance description must be at most 500 characters.'),
    ).toBeInTheDocument();
  });

  it('advances with a name and keeps the description', async () => {
    const { user, onNext } = renderStep(InstanceStep);
    await user.type(screen.getByLabelText('Instance name'), 'Acme Corp Chat');
    await user.type(screen.getByLabelText('Instance description (optional)'), 'Where we talk.');
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    expect(onNext).toHaveBeenCalledTimes(1);
    expect(screen.getByLabelText('Instance name')).toHaveValue('Acme Corp Chat');
    expect(screen.getByLabelText('Instance description (optional)')).toHaveValue('Where we talk.');
  });

  it('submits with method post', () => {
    renderStep(InstanceStep);
    const form = screen.getByRole('button', { name: 'Continue' }).closest('form');
    expect(form).toHaveAttribute('method', 'post');
  });

  it('goes back', async () => {
    const { user, onBack } = renderStep(InstanceStep);
    await user.click(screen.getByRole('button', { name: 'Back' }));
    expect(onBack).toHaveBeenCalledTimes(1);
  });
});
