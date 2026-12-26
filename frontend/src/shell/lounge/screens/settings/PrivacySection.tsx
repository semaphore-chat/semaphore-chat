/**
 * Settings > Privacy: whether pictures from other sites load on their own (`usePrivacySettings`).
 * The switch saves at once and goes back if the save fails. Under it, "Keep my voice out of replays"
 * (`useReplayVoiceSetting`), which counts as saved only when the server's answer says so.
 */
import type { JSX } from 'react';
import { Alert, Stack, Switch, Text } from '../../../../kit';
import { usePrivacySettings, useReplayVoiceSetting } from '../../../../data/privacySettings';
import { SectionHeading, SectionSkeleton } from './parts';

export const REMOTE_CONTENT_LABEL = 'Load pictures and previews from other sites';

export const KEEP_VOICE_LABEL = 'Keep my voice out of replays';
export const KEEP_VOICE_NOTE =
  "Semaphore Chat apps leave your voice out of replays when this is on. It can't stop someone using a changed app or another recorder.";

/** Off by default; disabled, with the reason, on a server too old to keep it. */
function ReplayVoiceSwitch(): JSX.Element {
  const replay = useReplayVoiceSetting();
  return (
    <Stack gap="sm">
      <Switch
        checked={replay.keepOut}
        onChange={replay.setKeepOut}
        disabled={!replay.supported}
        label={KEEP_VOICE_LABEL}
        description={KEEP_VOICE_NOTE}
      />
      {!replay.supported && (
        <Text tone="secondary" variant="meta">
          This server needs an update before you can turn this on.
        </Text>
      )}
      {replay.saving && (
        <Text tone="secondary" variant="meta">
          Saving…
        </Text>
      )}
      {replay.saveFailed && <Alert severity="danger">Couldn&apos;t save the setting. Try again.</Alert>}
    </Stack>
  );
}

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
      {!privacy.error && <ReplayVoiceSwitch />}
    </Stack>
  );
}
