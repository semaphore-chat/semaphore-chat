/**
 * The wizard's instance step: the classic InstanceSetupStep's name and optional
 * description. The name is the one required field.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { Stack, Text, TextField } from '../../../../kit';
import { validateInstanceDescription, validateInstanceName } from '../../../../data/onboarding';
import { StepActions } from './StepActions';
import type { OnboardingStepProps } from './types';

export function InstanceStep({ draft, update, onNext, onBack }: OnboardingStepProps): JSX.Element {
  const [nameError, setNameError] = useState<string | null>(null);
  const [descriptionError, setDescriptionError] = useState<string | null>(null);

  const handleSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const nextNameError = validateInstanceName(draft.instanceName);
    const nextDescriptionError = validateInstanceDescription(draft.instanceDescription);
    setNameError(nextNameError);
    setDescriptionError(nextDescriptionError);
    if (!nextNameError && !nextDescriptionError) {
      onNext();
    }
  };

  return (
    <form method="post" onSubmit={handleSubmit}>
      <Stack gap="lg">
        <Stack gap="sm">
          <Text variant="section" as="h2">
            Configure your instance
          </Text>
          <Text variant="body" tone="secondary" as="p">
            Set up the basic details for your Semaphore Chat instance.
          </Text>
        </Stack>

        <Stack gap="md">
          <TextField
            label="Instance name"
            name="instanceName"
            value={draft.instanceName}
            onChange={(value) => {
              update({ instanceName: value });
              setNameError(null);
            }}
            onBlur={() => setNameError(validateInstanceName(draft.instanceName))}
            error={nameError ?? undefined}
            helper={'This will be the name of your chat platform (e.g., "Acme Corp Chat", "My Team Hub")'}
            placeholder="My Awesome Chat Platform"
            required
          />
          <TextField
            label="Instance description (optional)"
            name="instanceDescription"
            value={draft.instanceDescription}
            onChange={(value) => {
              update({ instanceDescription: value });
              setDescriptionError(null);
            }}
            onBlur={() => setDescriptionError(validateInstanceDescription(draft.instanceDescription))}
            error={descriptionError ?? undefined}
            helper="A brief description of your instance's purpose"
            placeholder="Welcome to our team communication platform! Here we collaborate, share ideas, and stay connected."
            multiline
            rows={3}
          />
        </Stack>

        <StepActions onBack={onBack} />
      </Stack>
    </form>
  );
}
