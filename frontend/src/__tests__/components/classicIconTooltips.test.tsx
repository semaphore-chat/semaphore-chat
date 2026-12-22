import { describe, it, expect, vi } from 'vitest';
import { screen } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';
import CommunityFormLayout from '../../components/Community/CommunityFormLayout';
import { MessageEditForm } from '../../components/Message/MessageEditForm';
import { FilePreview } from '../../components/Message/FilePreview';
import AdminSetupStep from '../../components/Onboarding/AdminSetupStep';
import type { OnboardingData } from '../../components/Onboarding/OnboardingWizard';

const onboardingData: OnboardingData = {
  adminUsername: 'admin',
  adminPassword: 'password123',
  adminEmail: '',
  instanceName: 'My Instance',
  instanceDescription: '',
  defaultCommunityName: 'General',
  createDefaultCommunity: true,
  setupToken: 'setup-token',
  setupTokenRequired: false,
};

describe('classic icon button tooltips', () => {
  it('shows the label when hovering an enabled icon button', async () => {
    const { user } = renderWithProviders(
      <CommunityFormLayout
        title="Edit community"
        onGoBack={vi.fn()}
        onSubmit={vi.fn()}
        errorMessage=""
        isLoading={false}
        isFormValid
        submitButtonText="Save"
        loadingText="Saving"
      >
        <div />
      </CommunityFormLayout>,
    );

    await user.hover(screen.getByRole('button', { name: 'Go back' }));

    expect(await screen.findByRole('tooltip')).toHaveTextContent('Go back');
  });

  it('shows the label when hovering the span around a disabled icon button', async () => {
    const { user } = renderWithProviders(
      <MessageEditForm
        editText=""
        editAttachments={[]}
        onTextChange={vi.fn()}
        onSave={vi.fn()}
        onCancel={vi.fn()}
        onRemoveAttachment={vi.fn()}
      />,
    );

    const saveButton = screen.getByRole('button', { name: 'Save message' });
    expect(saveButton).toBeDisabled();
    expect(saveButton.parentElement?.tagName).toBe('SPAN');

    await user.hover(saveButton.parentElement!);

    expect(await screen.findByRole('tooltip')).toHaveTextContent('Save message');
  });

  it('shows the label on an absolutely positioned icon button', async () => {
    const file = new File(['preview'], 'photo.png', { type: 'image/png' });
    const { user } = renderWithProviders(
      <FilePreview
        files={[file]}
        previews={new Map([[0, 'blob:preview']])}
        onRemoveFile={vi.fn()}
      />,
    );

    await user.hover(screen.getByRole('button', { name: 'remove photo.png' }));

    expect(await screen.findByRole('tooltip')).toHaveTextContent('remove photo.png');
  });

  it('shows the label on an icon button inside an input adornment', async () => {
    const { user } = renderWithProviders(
      <AdminSetupStep
        data={onboardingData}
        updateData={vi.fn()}
        onNext={vi.fn()}
        onBack={vi.fn()}
      />,
    );

    await user.hover(screen.getByRole('button', { name: 'Show password' }));

    expect(await screen.findByRole('tooltip')).toHaveTextContent('Show password');
  });
});
