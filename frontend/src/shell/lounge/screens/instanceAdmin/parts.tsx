/**
 * The pieces every instance admin page shares: the page heading, a stat tile, a labelled value row, a usage bar and the
 * no-access notice.
 */
import { Children, type JSX, type ReactNode } from 'react';
import { Alert, Card, Icon, LinearProgress, Skeleton, Stack, Text, useWidthRange } from '../../../../kit';
import type { IconName, LinearProgressTone } from '../../../../kit';
import { SectionHeading } from '../settings/parts';

export function AdminHeading({ title, description }: { title: string; description: string }): JSX.Element {
  return <SectionHeading title={title} description={description} />;
}

/** A rounded tile linking to a page: the number, what it counts, and a chevron. */
export function StatTile({
  label,
  value,
  display,
  icon,
  onClick,
  lockedReason,
}: {
  label: string;
  value: number;
  /** The number as the tile shows it (a compact count); the accessible label keeps the full count. */
  display: string;
  icon: IconName;
  onClick?: () => void;
  /** Why the tile does not link (the page behind it is not open to this admin): shown as its title. */
  lockedReason?: string;
}): JSX.Element {
  const body = (
    <Stack gap="sm">
      <Stack gap="sm" direction="row" fill>
        <Icon name={icon} size="sm" tone="secondary" />
        <Text variant="name" as="p">
          {display}
        </Text>
        {onClick !== undefined && <Icon name="ChevronRight" size="sm" tone="secondary" />}
      </Stack>
      <Text tone="secondary">{label}</Text>
    </Stack>
  );
  const card =
    onClick === undefined ? (
      <Card>{body}</Card>
    ) : (
      <Card onClick={onClick} label={`${label}: ${value.toLocaleString()}`}>
        {body}
      </Card>
    );
  return lockedReason === undefined ? card : <div title={lockedReason}>{card}</div>;
}

/** One labelled value, right-aligned, as the storage panel lists them. */
export function ValueRow({ label, children }: { label: string; children: ReactNode }): JSX.Element {
  return (
    <Stack gap="md" direction="row">
      <Text tone="secondary" as="span">
        {label}
      </Text>
      <Stack fill align="start" gap="sm">
        <Text variant="name" as="span" truncate>
          {children}
        </Text>
      </Stack>
    </Stack>
  );
}

/** A used-of-total bar with its percentage, toned by how full it is. */
export function UsageBar({
  label,
  used,
  total,
  percent,
  tone,
  formatSize,
}: {
  label: string;
  used: number;
  total: number;
  percent: number;
  tone: LinearProgressTone;
  formatSize: (bytes: number) => string;
}): JSX.Element {
  return (
    <Stack gap="xs">
      <ValueRow label={label}>
        {`${formatSize(used)} / ${formatSize(total)} (${Math.round(percent)}%)`}
      </ValueRow>
      <LinearProgress label={`${label} ${Math.round(percent)}% used`} value={Math.min(percent, 100)} tone={tone} />
    </Stack>
  );
}

/** The page someone reached without the permission the server needs for it. */
export function NoAccess({ title, onBack }: { title: string; onBack: () => void }): JSX.Element {
  return (
    <Stack gap="lg">
      <AdminHeading title={title} description="This page is for instance administrators." />
      <Alert severity="warning" title="You don't have access" action={{ label: 'Back to admin', onClick: onBack }}>
        Your instance roles don&apos;t include the permission this page needs.
      </Alert>
    </Stack>
  );
}

/** A page that failed to load: the error and Try again (the page's own heading is above it). */
export function LoadError({ title, onRetry }: { title: string; onRetry: () => void }): JSX.Element {
  return (
    <Alert severity="danger" title={`Couldn't load ${title.toLowerCase()}`} action={{ label: 'Try again', onClick: onRetry }}>
      Check your connection and try again.
    </Alert>
  );
}

/** A named loading region of placeholder rows (the page's own heading is above it). */
export function LoadingRows({ label, rows = 4 }: { label: string; rows?: number }): JSX.Element {
  return (
    <div role="status" aria-label={label}>
      <Stack gap="sm">
        {Array.from({ length: rows }, (_, index) => (
          <Skeleton key={index} shape="rect" height="lg" />
        ))}
      </Stack>
    </div>
  );
}

/** A page's filters: side by side with equal room at wide, one under the other below (a phone's fields are full width). */
export function FilterRow({ children }: { children: ReactNode }): JSX.Element {
  const wide = useWidthRange() === 'wide';
  return (
    <Stack gap="sm" direction={wide ? 'row' : 'column'} wrap={wide}>
      {Children.map(children, (child) => (
        <div style={wide ? { flex: '1 1 0', minWidth: 0 } : undefined}>{child}</div>
      ))}
    </Stack>
  );
}

/** A quiet "nothing here" line. */
export function EmptyLine({ children }: { children: ReactNode }): JSX.Element {
  return (
    <Text tone="secondary" as="p">
      {children}
    </Text>
  );
}
