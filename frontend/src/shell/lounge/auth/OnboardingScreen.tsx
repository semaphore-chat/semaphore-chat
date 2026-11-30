/**
 * First-run onboarding in the Lounge: the classic wizard's five steps on the kit's
 * SingleColumn (wide), behind the design preview like the other auth screens. The
 * status, setup token, fields' rules and the setup request are headless (data/onboarding);
 * this screen owns only the step and the draft.
 *
 * Page states follow OnboardingPage: a spinner while the status loads, a danger Alert
 * with Retry when it fails, a redirect to sign-in when the instance no longer needs setup,
 * and the classic message when the server neither requires nor sends a setup token.
 */
import { useCallback, useEffect, useRef, useState, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Alert, LinearProgress, SingleColumn, Spinner, Stack, Text } from '../../../kit';
import {
  createOnboardingDraft,
  onboardingSetupToken,
  useOnboardingStatus,
  type OnboardingDraft,
} from '../../../data/onboarding';
import { AdminAccountStep } from './onboarding/AdminAccount';
import { CommunityStep } from './onboarding/Community';
import { DoneStep } from './onboarding/Done';
import { InstanceStep } from './onboarding/Instance';
import { WelcomeStep } from './onboarding/Welcome';
import type { OnboardingStepProps } from './onboarding/types';

const STEP_COUNT = 5;

interface OnboardingFlowProps {
  setupToken: string;
  setupTokenRequired: boolean;
  onComplete(): void;
}

/** The wizard once the status is known: the draft outlives the steps, so Back keeps every value. */
function OnboardingFlow({ setupToken, setupTokenRequired, onComplete }: OnboardingFlowProps): JSX.Element {
  const [step, setStep] = useState(0);
  const [draft, setDraft] = useState<OnboardingDraft>(() =>
    createOnboardingDraft(setupToken, setupTokenRequired),
  );

  const update = useCallback((patch: Partial<OnboardingDraft>) => {
    setDraft((previous) => ({ ...previous, ...patch }));
  }, []);
  const onNext = useCallback(() => setStep((current) => Math.min(current + 1, STEP_COUNT - 1)), []);
  const onBack = useCallback(() => setStep((current) => Math.max(current - 1, 0)), []);

  const stepProps: OnboardingStepProps = { draft, update, onNext, onBack };

  return (
    <SingleColumn
      title="Set up Semaphore Chat"
      lead="Let's set up your new chat instance."
      width="wide"
    >
      <Stack gap="lg">
        <Stack gap="xs">
          <Text variant="meta" tone="secondary">
            Step {step + 1} of {STEP_COUNT}
          </Text>
          <LinearProgress
            label={`Setup step ${step + 1} of ${STEP_COUNT}`}
            value={((step + 1) / STEP_COUNT) * 100}
          />
        </Stack>

        {step === 0 && <WelcomeStep onNext={onNext} />}
        {step === 1 && <AdminAccountStep {...stepProps} />}
        {step === 2 && <InstanceStep {...stepProps} />}
        {step === 3 && <CommunityStep {...stepProps} />}
        {step === 4 && <DoneStep {...stepProps} onComplete={onComplete} />}
      </Stack>
    </SingleColumn>
  );
}

export function OnboardingScreen(): JSX.Element | null {
  const { status, loading, error, retry, refresh } = useOnboardingStatus();
  const navigate = useNavigate();
  // Set once this visit finishes setup: the refreshed status then says setup isn't needed, and the admin goes into
  // the app, not to sign-in.
  const completed = useRef(false);
  const redirectToLogin = !loading && !error && status !== undefined && !status.needsSetup;

  useEffect(() => {
    if (redirectToLogin && !completed.current) navigate('/login', { replace: true });
  }, [redirectToLogin, navigate]);

  if (loading) {
    return (
      <SingleColumn title="Set up Semaphore Chat">
        <Stack gap="md" align="start">
          <Spinner size="lg" label="Loading setup status" />
        </Stack>
      </SingleColumn>
    );
  }

  if (error || status === undefined) {
    return (
      <SingleColumn title="Set up Semaphore Chat">
        <Alert
          severity="danger"
          action={{ label: 'Retry', onClick: retry }}
        >
          Failed to load onboarding status. Please refresh the page or contact support.
        </Alert>
      </SingleColumn>
    );
  }

  if (redirectToLogin) {
    return null;
  }

  const setupToken = onboardingSetupToken(status);
  if (setupToken === null) {
    return (
      <SingleColumn title="Set up Semaphore Chat">
        <Alert severity="danger" announce={false}>
          Setup token is missing. Please refresh the page.
        </Alert>
      </SingleColumn>
    );
  }

  return (
    <OnboardingFlow
      setupToken={setupToken}
      setupTokenRequired={status.setupTokenRequired}
      onComplete={async () => {
        completed.current = true;
        await refresh();
        navigate('/', { replace: true });
      }}
    />
  );
}
