/**
 * The wizard's first step: what the instance gives the user, then the way on.
 * The classic WelcomeStep's list, on the kit.
 */
import type { JSX } from 'react';
import { Button, Icon, ListRow, Stack, Text } from '../../../../kit';
import type { IconName } from '../../../../kit';

const FEATURES: ReadonlyArray<{ icon: IconName; title: string; body: string }> = [
  {
    icon: 'MessageSquare',
    title: 'Real-time messaging',
    body: 'Instant chat with channels, direct messages, and voice/video calls',
  },
  {
    icon: 'Users',
    title: 'Community management',
    body: 'Organize your team with communities, roles, and permissions',
  },
  {
    icon: 'Shield',
    title: 'Complete privacy',
    body: 'Your data stays on your servers - no third-party access',
  },
  {
    icon: 'Play',
    title: 'Lightning fast',
    body: 'Built with modern technology for optimal performance',
  },
];

export interface WelcomeStepProps {
  onNext(): void;
}

export function WelcomeStep({ onNext }: WelcomeStepProps): JSX.Element {
  return (
    <Stack gap="lg">
      <Stack gap="sm">
        <Text variant="section" as="h2">
          Welcome to your new Semaphore Chat instance
        </Text>
        <Text variant="body" tone="secondary" as="p">
          Semaphore Chat is a self-hosted communication platform that gives you complete control
          over your team&apos;s chat experience. Let&apos;s get you set up in just a few minutes.
        </Text>
      </Stack>

      <Stack gap="xs">
        {FEATURES.map((feature) => (
          <ListRow
            key={feature.title}
            size="lg"
            leading={<Icon name={feature.icon} tone="accent" />}
            primary={feature.title}
            secondary={feature.body}
          />
        ))}
      </Stack>

      <Text variant="body" tone="secondary" as="p">
        This setup wizard guides you through creating your admin account, configuring your
        instance, and setting up your first community.
      </Text>

      <Stack direction="row" gap="sm">
        <Button variant="primary" onClick={onNext}>
          Let&apos;s get started
        </Button>
      </Stack>
    </Stack>
  );
}
