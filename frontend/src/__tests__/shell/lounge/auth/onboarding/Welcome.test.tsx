/**
 * The Lounge wizard's welcome step: what the instance offers and the one way on.
 */
import { describe, it, expect } from 'vitest';
import { screen } from '@testing-library/react';
import { WelcomeStep } from '../../../../../shell/lounge/auth/onboarding/Welcome';
import { renderStep } from './stepHarness';

describe('WelcomeStep', () => {
  it('lists what the instance gives the user', () => {
    renderStep(WelcomeStep);
    expect(screen.getByRole('heading', { name: 'Welcome to your new Semaphore Chat instance' })).toBeInTheDocument();
    expect(screen.getByText('Real-time messaging')).toBeInTheDocument();
    expect(screen.getByText('Community management')).toBeInTheDocument();
    expect(screen.getByText('Complete privacy')).toBeInTheDocument();
    expect(screen.getByText('Lightning fast')).toBeInTheDocument();
  });

  it("starts the wizard with Let's get started", async () => {
    const { user, onNext } = renderStep(WelcomeStep);
    await user.click(screen.getByRole('button', { name: "Let's get started" }));
    expect(onNext).toHaveBeenCalledTimes(1);
  });

  it('has no Back on the first step', () => {
    renderStep(WelcomeStep);
    expect(screen.queryByRole('button', { name: 'Back' })).toBeNull();
  });
});
