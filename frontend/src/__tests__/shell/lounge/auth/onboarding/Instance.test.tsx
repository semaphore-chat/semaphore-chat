/**
 * The Lounge wizard's instance step: a required name, an optional description, and
 * Continue advancing only with a name.
 */
import { describe, it, expect } from 'vitest';
import { screen } from '@testing-library/react';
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
