/**
 * The wizard's last step: the classic CompletionStep's summary, the setup token
 * the operator pastes (only when the server requires one), the one setup request,
 * then the success message while the new admin is signed in. Where it goes next
 * is the parent's `onComplete`, after the same two-second look at the success.
 */
import { useEffect, useRef, useState, type FormEvent, type JSX } from 'react';
import { Alert, Icon, type IconName, Spinner, Stack, Text, TextField } from '../../../../kit';
import { useSignIn } from '../../../../data/auth';
import { useSetupInstance } from '../../../../data/onboarding';
import { StepActions } from './StepActions';
import type { OnboardingStepProps } from './types';

/** What the backend answers when the pasted setup token is wrong. */
const INVALID_SETUP_TOKEN_MESSAGE = 'Invalid setup token';

/** How long the success message stays up before the app opens, as classic. */
const SUCCESS_DELAY_MS = 2000;

export interface DoneStepProps extends OnboardingStepProps {
  onComplete(): void;
}

/** A summary line whose value wraps: a long name or email stays readable instead of cutting off. */
function SummaryRow({ icon, title, value }: { icon: IconName; title: string; value: string }): JSX.Element {
  return (
    <Stack direction="row" gap="md" align="start">
      <Icon name={icon} tone="accent" />
      <Stack gap="xs" fill>
        <Text variant="body" tone="secondary">
          {title}
        </Text>
        <Text variant="meta" tone="secondary" as="p">
          <span style={{ overflowWrap: 'anywhere' }}>{value}</span>
        </Text>
      </Stack>
    </Stack>
  );
}

export function DoneStep({ draft, update, onBack, onComplete }: DoneStepProps): JSX.Element {
  const { submit, pending, error } = useSetupInstance();
  const { submit: signIn } = useSignIn();
  const [completed, setCompleted] = useState(false);
  const timer = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!(await submit(draft))) return;
    setCompleted(true);
    // The classic step completes even when this automatic sign-in fails; the
    // parent then opens the app, and a signed-out session lands on sign-in.
    await signIn(draft.adminUsername, draft.adminPassword);
    timer.current = window.setTimeout(onComplete, SUCCESS_DELAY_MS);
  };

  const tokenMissing = draft.setupTokenRequired && !draft.setupToken.trim();

  if (completed) {
    return (
      <Stack gap="md" align="start">
        <Icon name="CircleCheck" size="xl" tone="positive" />
        <Text variant="section" as="h2">
          Setup complete
        </Text>
        <Text variant="body" tone="secondary" as="p">
          Your Semaphore Chat instance is ready to use. Logging you in automatically...
        </Text>
        <Spinner size="lg" label="Signing in" />
      </Stack>
    );
  }

  return (
    <form method="post" onSubmit={handleSubmit}>
      <Stack gap="lg">
        <Stack gap="sm">
          <Text variant="section" as="h2">
            Ready to launch
          </Text>
          <Text variant="body" tone="secondary" as="p">
            Review your configuration and complete the setup.
          </Text>
        </Stack>

        <Stack gap="md">
          <Text variant="bodyStrong">Configuration summary</Text>
          <SummaryRow
            icon="User"
            title="Admin account"
            value={`Username: ${draft.adminUsername}${draft.adminEmail ? ` • Email: ${draft.adminEmail}` : ''}`}
          />
          <SummaryRow
            icon="Settings"
            title="Instance configuration"
            value={`Name: ${draft.instanceName}${draft.instanceDescription ? ` • ${draft.instanceDescription}` : ''}`}
          />
          {draft.createDefaultCommunity && (
            <SummaryRow
              icon="Users"
              title="Default community"
              value={`"${draft.defaultCommunityName}" with #general, #announcements, and voice-chat channels`}
            />
          )}
        </Stack>

        {draft.setupTokenRequired && (
          <>
            <Alert severity="info" title="Where is my setup token?" announce={false}>
              <Stack gap="xs">
                <Text variant="body" as="p">
                  The backend prints it in its log, on a line containing Setup token:. If you set
                  SETUP_TOKEN in the backend&apos;s environment, enter that value.
                </Text>
                <Text variant="meta" as="p">
                  docker compose logs backend | grep &quot;Setup token:&quot;
                </Text>
                <Text variant="meta" as="p">
                  kubectl logs -l app.kubernetes.io/component=backend --tail=-1 | grep &quot;Setup token:&quot;
                </Text>
              </Stack>
            </Alert>
            <TextField
              label="Setup token"
              name="setupToken"
              value={draft.setupToken}
              onChange={(value) => update({ setupToken: value })}
              autoComplete="off"
              spellCheck={false}
              helper="Proves you can see this server, so nobody else can set it up first"
              disabled={pending}
              required
            />
          </>
        )}

        {error && (
          <Alert severity="danger" title="Setup failed">
            {error === INVALID_SETUP_TOKEN_MESSAGE
              ? 'This setup token doesn\'t match the token in the backend log. Copy the value after "Setup token:" from the most recent line and try again.'
              : error}
          </Alert>
        )}

        <Alert severity="info" title="What happens next" announce={false}>
          <Stack gap="xs">
            <Text variant="body" as="p">
              Your admin account will be created with full permissions.
            </Text>
            <Text variant="body" as="p">
              An invite code will be generated for adding more users.
            </Text>
            <Text variant="body" as="p">
              You&apos;ll be signed in with your new credentials, then taken into the app.
            </Text>
          </Stack>
        </Alert>

        <StepActions
          onBack={onBack}
          backDisabled={pending}
          submitLabel={pending ? 'Setting up...' : 'Complete setup'}
          loading={pending}
          submitDisabled={tokenMissing}
        />
      </Stack>
    </form>
  );
}
