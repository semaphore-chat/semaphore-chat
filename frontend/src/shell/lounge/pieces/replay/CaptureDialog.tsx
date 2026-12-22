/**
 * Capture a replay, in a call (the old `CaptureReplayModal`, on `useReplayCapture`): how much (a preset or a custom
 * trim) and where it goes. A dialog, a sheet on a phone; its own chunk, fetched when first opened. The clip is made
 * after the dialog closes (`useReplayClipJobs`, the shell). Closing it cancels a request still on its way.
 */
import { type JSX } from 'react';
import { Button, Icon, RadioGroup, SelectField, Stack, Text } from '../../../../kit';
import {
  DURATION_PRESETS,
  useReplayCapture,
  type ReplayDestination,
  type ReplayMinutes,
} from '../../../../data/replayCapture';
import { AdaptiveDialog } from '../channelAdmin/AdaptiveDialog';
import { ReplayTrim } from './ReplayTrim';

const DESTINATIONS: readonly { value: ReplayDestination; label: string; description: string }[] = [
  { value: 'library', label: 'Save to my library', description: 'Access later in Settings, under Clips' },
  { value: 'channel', label: 'Share to channel', description: 'Post in a channel and save to your library' },
  { value: 'dm', label: 'Share to DM', description: 'Send to a conversation and save to your library' },
  { value: 'download', label: 'Download only', description: 'Download to your device without saving to server' },
];

export interface CaptureDialogProps {
  open: boolean;
  /** The call's community, whose text channels "Share to channel" lists; a DM call has none. */
  communityId: string | undefined;
  onClose(): void;
}

export default function CaptureDialog({ open, communityId, onClose }: CaptureDialogProps): JSX.Element {
  const capture = useReplayCapture({ open, communityId, onClose });
  const { customTrim, destination, duration, isCapturing, isDownloading } = capture;
  const busy = isCapturing || isDownloading;
  // A trim has no range until its preview arrives.
  const waitingForPreview = customTrim && capture.snapshotId === null;
  const preset = DURATION_PRESETS.find((p) => p.minutes === duration);
  return (
    <AdaptiveDialog
      open={open}
      onClose={onClose}
      title="Capture Replay"
      size="md"
      keepShape={customTrim}
      actions={
        <>
          <Button variant="ghost" disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="primary"
            startIcon={<Icon name="ImagePlay" size="sm" />}
            loading={busy}
            disabled={waitingForPreview}
            onClick={() => void capture.capture()}
          >
            {isDownloading ? 'Downloading...' : isCapturing ? 'Capturing...' : 'Capture'}
          </Button>
        </>
      }
    >
      <Stack gap="lg">
        <Stack gap="sm">
          <RadioGroup
            label="How much time would you like to capture?"
            orientation="horizontal"
            value={customTrim ? '' : String(duration)}
            onChange={(value) => {
              capture.setDuration(Number(value) as ReplayMinutes);
              capture.setCustomTrim(false);
            }}
            disabled={busy}
            options={DURATION_PRESETS.map((p) => ({
              value: String(p.minutes),
              label: p.label,
              description: `~${p.estimatedSizeMB}MB`,
            }))}
          />
          <Button
            variant={customTrim ? 'primary' : 'soft'}
            startIcon={<Icon name="Scissors" size="sm" />}
            aria-pressed={customTrim}
            fullWidth
            disabled={busy}
            onClick={() => {
              // A new preview gives its own range and snapshot.
              capture.setSnapshotId(null);
              capture.setCustomTrim(!customTrim);
            }}
          >
            {customTrim ? 'Custom Trim (Active)' : 'Custom Trim'}
          </Button>
          {customTrim && (
            <ReplayTrim onRangeChange={capture.setRange} onSnapshotChange={capture.setSnapshotId} />
          )}
        </Stack>
        <RadioGroup
          label="What would you like to do with the clip?"
          value={destination}
          onChange={(value) => capture.setDestination(value as ReplayDestination)}
          disabled={busy}
          options={DESTINATIONS.filter((d) => d.value !== 'channel' || communityId !== undefined)}
        />
        {destination === 'channel' && (
          <SelectField
            label="Select Channel"
            value={capture.channelId}
            onChange={capture.setChannelId}
            disabled={busy || capture.channelsLoading}
            placeholder={capture.channelsLoading ? 'Loading channels…' : 'Choose a channel'}
            helper={
              !capture.channelsLoading && capture.textChannels.length === 0
                ? 'This community has no text channels.'
                : undefined
            }
            options={capture.textChannels.map((c) => ({ value: c.id, label: `#${c.name}` }))}
          />
        )}
        {destination === 'dm' && (
          <SelectField
            label="Select DM"
            value={capture.dmGroupId}
            onChange={capture.setDmGroupId}
            disabled={busy || capture.dmsLoading}
            placeholder={capture.dmsLoading ? 'Loading conversations…' : 'Choose a conversation'}
            helper={!capture.dmsLoading && capture.dms.length === 0 ? 'You have no conversations yet.' : undefined}
            options={capture.dms.map((dm) => ({
              value: dm.id,
              label: dm.members.map((m) => m.user.username).join(', '),
            }))}
          />
        )}
        {!customTrim && (
          <Text variant="meta" tone="secondary" as="p">
            {`Note: The replay will be captured from your current screen share buffer. Make sure you've been sharing your screen for at least ${preset?.label} to capture the full duration.`}
          </Text>
        )}
      </Stack>
    </AdaptiveDialog>
  );
}
