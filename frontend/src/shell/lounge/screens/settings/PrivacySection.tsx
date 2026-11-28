/**
 * Settings > Privacy in the new shell: whether pictures from other sites load on their own (`usePrivacySettings`,
 * shared with the old page). The switch saves at once and goes back if the save fails. The nav leaves the section out
 * on a server without the setting.
 */
import type { JSX } from 'react';
import { Alert, Stack, Switch, Text } from '../../../../kit';
import { usePrivacySettings } from '../../../../data/privacySettings';
import { SectionHeading, SectionSkeleton } from './parts';

export const REMOTE_CONTENT_LABEL = 'Load pictures and previews from other sites';

export function PrivacySection(): JSX.Element {
  const privacy = usePrivacySettings();
  if (privacy.loading) return <SectionSkeleton title="Privacy" label="Loading privacy settings" rows={1} />;
  return (
    <Stack gap="lg">
      <SectionHeading title="Privacy" />
      {privacy.error || privacy.loadRemoteContent === undefined ? (
        <Alert severity="danger">Couldn&apos;t load your privacy settings.</Alert>
      ) : (
        <Stack gap="sm">
          <Switch
            checked={privacy.loadRemoteContent}
            onChange={privacy.setLoadRemoteContent}
            disabled={privacy.saving}
            label={REMOTE_CONTENT_LABEL}
            description="Shows link pictures, site icons, GIFs and webhook avatars automatically. Turn this off to keep other sites from seeing your IP address: links then show their text only."
          />
          <Text tone="secondary" variant="meta">
            GIFs you browse in the GIF picker always load. Older desktop builds and other clients may still load
            pictures.
          </Text>
          {privacy.saveFailed && <Alert severity="danger">Couldn&apos;t save the setting. Try again.</Alert>}
        </Stack>
      )}
    </Stack>
  );
}
