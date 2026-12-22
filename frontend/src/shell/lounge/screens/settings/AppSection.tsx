/**
 * Settings > Get the app: the native app for this device and, wherever the browser offers it, installing the web app
 * (the section is listed only where there is one of the two).
 */
import { useState, type JSX } from 'react';
import { Button, Icon, Stack, Text } from '../../../../kit';
import { openInNewTab } from '../../../../data/nativeAppNudge';
import { SectionHeading, SettingsGroup } from './parts';
import { useAppSection } from './useAppSection';

const INSTALL_TITLE = 'Install the web app';

export function AppSection(): JSX.Element | null {
  const { shown, download, canInstall, promptInstall } = useAppSection();
  const [prompting, setPrompting] = useState(false);
  if (!shown) return null;

  const install = canInstall && (
    <Stack gap="sm">
      <Text tone="secondary">Semaphore Chat gets its own window on this device, with better notifications.</Text>
      <div>
        <Button
          variant={download ? 'soft' : 'primary'}
          loading={prompting}
          onClick={() => {
            setPrompting(true);
            void promptInstall().finally(() => setPrompting(false));
          }}
        >
          Install
        </Button>
      </div>
    </Stack>
  );

  if (!download) {
    return (
      <Stack gap="lg">
        <SectionHeading title={INSTALL_TITLE} />
        {install}
      </Stack>
    );
  }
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
      {install && <SettingsGroup title={INSTALL_TITLE}>{install}</SettingsGroup>}
    </Stack>
  );
}
