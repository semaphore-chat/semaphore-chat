/**
 * A step on the real kit, with its draft held by a small harness: typing updates the
 * draft the way the wizard does, and Continue/Back call the spies a test asserts on.
 */
import { useState, type ComponentType } from 'react';
import { vi } from 'vitest';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { createOnboardingDraft, type OnboardingDraft } from '../../../../../data/onboarding';
import type { OnboardingStepProps } from '../../../../../shell/lounge/auth/onboarding/types';

type StepComponent = ComponentType<OnboardingStepProps & { onComplete: () => void }>;

export function renderStep(Step: StepComponent, initial: Partial<OnboardingDraft> = {}) {
  const onNext = vi.fn();
  const onBack = vi.fn();
  const onComplete = vi.fn();

  function Harness() {
    const [draft, setDraft] = useState<OnboardingDraft>(() => ({
      ...createOnboardingDraft('', true),
      ...initial,
    }));
    return (
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <Step
          draft={draft}
          update={(patch) => setDraft((previous) => ({ ...previous, ...patch }))}
          onNext={onNext}
          onBack={onBack}
          onComplete={onComplete}
        />
      </KitProvider>
    );
  }

  return { ...renderWithProviders(<Harness />), onNext, onBack, onComplete };
}
