/**
 * The Lounge wizard's first-community step: the switch, the name required only while
 * it is on, and the channels the server will create.
 */
import { describe, it, expect } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { CommunityStep } from '../../../../../shell/lounge/auth/onboarding/Community';
import { renderStep } from './stepHarness';

describe('CommunityStep', () => {
  it('starts with a default community named General', () => {
    renderStep(CommunityStep);
    expect(screen.getByRole('switch', { name: 'Create a default community' })).toBeChecked();
    expect(screen.getByLabelText('Community name')).toHaveValue('General');
    expect(screen.getByText('#general')).toBeInTheDocument();
    expect(screen.getByText('#announcements')).toBeInTheDocument();
    expect(screen.getByText('voice-chat')).toBeInTheDocument();
  });

  it('requires a name while the switch is on', async () => {
    const { user, onNext } = renderStep(CommunityStep);
    await user.clear(screen.getByLabelText('Community name'));
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(
      await screen.findByText('Community name is required when creating a default community.'),
    ).toBeInTheDocument();
    expect(onNext).not.toHaveBeenCalled();
  });

  it('hides the name and warns when the switch is off, then continues', async () => {
    const { user, onNext } = renderStep(CommunityStep);
    await user.click(screen.getByRole('switch', { name: 'Create a default community' }));

    expect(screen.queryByLabelText('Community name')).toBeNull();
    expect(
      screen.getByText('You can create communities and channels later from the main interface.'),
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(onNext).toHaveBeenCalledTimes(1);
  });

  it('refuses a name longer than the server allows on submit', async () => {
    const { user, onNext } = renderStep(CommunityStep);
    await user.clear(screen.getByLabelText('Community name'));
    fireEvent.change(screen.getByLabelText('Community name'), {
      target: { value: 'a'.repeat(101) },
    });
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    expect(
      await screen.findByText('Community name must be at most 100 characters.'),
    ).toBeInTheDocument();
    expect(onNext).not.toHaveBeenCalled();
  });

  it('keeps the entered name and advances', async () => {
    const { user, onNext } = renderStep(CommunityStep);
    await user.clear(screen.getByLabelText('Community name'));
    await user.type(screen.getByLabelText('Community name'), 'Acme');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(onNext).toHaveBeenCalledTimes(1);
    expect(screen.getByLabelText('Community name')).toHaveValue('Acme');
  });

  it('submits with method post', () => {
    renderStep(CommunityStep);
    const form = screen.getByRole('button', { name: 'Continue' }).closest('form');
    expect(form).toHaveAttribute('method', 'post');
  });

  it('goes back', async () => {
    const { user, onBack } = renderStep(CommunityStep);
    await user.click(screen.getByRole('button', { name: 'Back' }));
    expect(onBack).toHaveBeenCalledTimes(1);
  });
});
