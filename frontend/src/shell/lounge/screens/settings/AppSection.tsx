/** Settings > Get the app: the native app for this device (the section is listed only where there is one). */
import type { JSX } from 'react';
import { Button, Icon, Stack, Text } from '../../../../kit';
import { openInNewTab, useNativeAppDownload } from '../../../../data/nativeAppNudge';
import { SectionHeading } from './parts';

export function AppSection(): JSX.Element | null {
  const download = useNativeAppDownload();
  if (!download) return null;
  const { otherPackages } = download;
  return (
    <Stack gap="lg">
      <SectionHeading title={download.title} />
      <Text tone="secondary">{download.text}</Text>
      <Stack gap="sm">
        <div>
          <Button variant="primary" startIcon={<Icon name="Download" size="sm" />} onClick={() => openInNewTab(download.url)}>
            Download
          </Button>
        </div>
        {otherPackages && (
          <div>
            <Button variant="text" onClick={() => openInNewTab(otherPackages.url)}>
              {otherPackages.label}
            </Button>
          </div>
        )}
      </Stack>
    </Stack>
  );
}
