/** The pieces every user settings section shares: its heading, a titled group of rows, and its loading state. */
import type { JSX, ReactNode } from 'react';
import { Skeleton, Stack, Text, useWidthRange } from '../../../../kit';

/**
 * The section's heading (the content island's h2) and an optional line under it. A phone's header already names the
 * section (the template's title beside Back), so there the heading is left out.
 */
export function SectionHeading({ title, description }: { title: string; description?: string }): JSX.Element | null {
  const phone = useWidthRange() === 'phone';
  if (phone && description === undefined) return null;
  return (
    <Stack gap="xs">
      {!phone && (
        <Text variant="title" as="h2">
          {title}
        </Text>
      )}
      {description !== undefined && <Text tone="secondary">{description}</Text>}
    </Stack>
  );
}

/** A titled group of settings in a section ("Desktop", "Sounds"). */
export function SettingsGroup({ title, children }: { title: string; children: ReactNode }): JSX.Element {
  return (
    <Stack gap="sm">
      <Text variant="name" as="h3">
        {title}
      </Text>
      {children}
    </Stack>
  );
}

/** A section while its settings load: the heading, then placeholder rows. Announced by its label. */
export function SectionSkeleton({ title, label, rows = 4 }: { title: string; label: string; rows?: number }): JSX.Element {
  return (
    <Stack gap="lg">
      <SectionHeading title={title} />
      <div role="status" aria-label={label}>
        <Stack gap="md">
          {Array.from({ length: rows }, (_, index) => (
            <Skeleton key={index} shape="text" lines={2} />
          ))}
        </Stack>
      </div>
    </Stack>
  );
}
