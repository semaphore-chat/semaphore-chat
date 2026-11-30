/** What every wizard step receives: the draft, a way to change it, and where to go next. */
import type { OnboardingDraft } from '../../../../data/onboarding';

export interface OnboardingStepProps {
  draft: OnboardingDraft;
  update(patch: Partial<OnboardingDraft>): void;
  onNext(): void;
  onBack(): void;
}
