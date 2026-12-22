import type { JSX } from 'react';
import { Alert, Button, Card, KitProvider, Stack, Text } from '../../kit';
import { openInNewTab } from '../../data/nativeAppNudge';
import { useAppearance } from '../../hooks/useAppearance';
import type { NativeAppDownload } from '../../utils/nativeApps';

export interface NativeAppCardProps {
  download: NativeAppDownload;
  /** The floating offer, with its "Not now"; without it, the settings page's permanent card. */
  onDismiss?: () => void;
}

function Content({ download, onDismiss }: NativeAppCardProps): JSX.Element {
  const { title, text, url, otherPackages } = download;
  const get = { label: 'Download', onClick: () => openInNewTab(url) };
  const other = otherPackages && { label: otherPackages.label, onClick: () => openInNewTab(otherPackages.url) };
  if (onDismiss) {
    return (
      <Alert severity="info" title={title} action={get} secondaryAction={other} onClose={onDismiss} announce={false}>
        {text}
      </Alert>
    );
  }
  return (
    <Card>
      <Text variant="title" as="h2">
        {title}
      </Text>
      <Text tone="secondary">{text}</Text>
      <Stack direction="row" gap="sm" wrap>
        <Button variant="primary" onClick={get.onClick}>
          {get.label}
        </Button>
        {other && (
          <Button variant="text" onClick={other.onClick}>
            {other.label}
          </Button>
        )}
      </Stack>
    </Card>
  );
}

/**
 * The classic shell's look of the native app offer and settings entry, from the kit. Loaded on demand (the kit brings
 * its own fonts, which the old shell's first page load must not carry), as the "new design" strip is.
 */
export default function NativeAppCard(props: NativeAppCardProps): JSX.Element {
  const { baseColor, mode, intensity } = useAppearance();
  return (
    <KitProvider base={baseColor} mode={mode} intensity={intensity}>
      <Content {...props} />
    </KitProvider>
  );
}
