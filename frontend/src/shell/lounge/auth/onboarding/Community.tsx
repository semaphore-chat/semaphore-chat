/**
 * The wizard's first-community step: the classic CommunitySetupStep's switch,
 * name and the channels the server will create.
 */
import { useState, type FormEvent, type JSX } from 'react';
import { Alert, Icon, ListRow, Stack, Switch, Text, TextField } from '../../../../kit';
import { validateCommunityName } from '../../../../data/onboarding';
import { StepActions } from './StepActions';
import type { OnboardingStepProps } from './types';

const CHANNELS: ReadonlyArray<{ icon: 'Hash' | 'Megaphone' | 'Volume2'; name: string; body: string }> = [
  { icon: 'Hash', name: '#general', body: 'Main text channel for general discussion' },
  { icon: 'Megaphone', name: '#announcements', body: 'Important updates and notifications' },
  { icon: 'Volume2', name: 'voice-chat', body: 'Voice and video calls' },
];

export function CommunityStep({ draft, update, onNext, onBack }: OnboardingStepProps): JSX.Element {
  const [nameError, setNameError] = useState<string | null>(null);

  const handleSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const nextNameError = validateCommunityName(
      draft.defaultCommunityName,
      draft.createDefaultCommunity,
    );
    setNameError(nextNameError);
    if (!nextNameError) {
      onNext();
    }
  };

  return (
    <form method="post" onSubmit={handleSubmit}>
      <Stack gap="lg">
        <Stack gap="sm">
          <Text variant="section" as="h2">
            Create your first community
          </Text>
          <Text variant="body" tone="secondary" as="p">
            Communities are like servers - they contain channels where your team can chat.
          </Text>
        </Stack>

        <Stack gap="md">
          <Switch
            checked={draft.createDefaultCommunity}
            onChange={(checked) => {
              update({ createDefaultCommunity: checked });
              setNameError(null);
            }}
            label="Create a default community"
          />

          {draft.createDefaultCommunity ? (
            <Stack gap="md">
              <TextField
                label="Community name"
                name="defaultCommunityName"
                value={draft.defaultCommunityName}
                onChange={(value) => {
                  update({ defaultCommunityName: value });
                  setNameError(null);
                }}
                onBlur={() =>
                  setNameError(
                    validateCommunityName(draft.defaultCommunityName, draft.createDefaultCommunity),
                  )
                }
                error={nameError ?? undefined}
                helper="This will be your main community where team members gather"
                placeholder="General"
              />

              <Alert severity="info" title="Default channels will be created" announce={false}>
                <Stack gap="xs">
                  {CHANNELS.map((channel) => (
                    <ListRow
                      key={channel.name}
                      size="lg"
                      leading={<Icon name={channel.icon} />}
                      primary={channel.name}
                      secondary={channel.body}
                    />
                  ))}
                </Stack>
              </Alert>
            </Stack>
          ) : (
            <Alert severity="warning" announce={false}>
              You can create communities and channels later from the main interface.
            </Alert>
          )}
        </Stack>

        <StepActions onBack={onBack} />
      </Stack>
    </form>
  );
}
