/**
 * Capture a replay, in a call (the old `CaptureReplayModal`, on `useReplayCapture`): how much (a preset or a custom
 * trim), its name and where it goes. A dialog, a sheet on a phone; its own chunk, fetched when first opened. It
 * waits while the clip is made and then offers to show it on the profile; closed before that, the end is a notice
 * (`useReplayClipJobs`, the shell). Closing it cancels a request still on its way.
 */
import { useEffect, useState, type JSX } from 'react';
import { CLIPS_NOT_ENCRYPTED } from '../../../../data/chat/dmSend';
import { useEncryptedChats } from '../../../../data/chat/useEncryptedChats';
import {
  Alert,
  Button,
  ColourDot,
  Icon,
  RadioGroup,
  SelectField,
  Spinner,
  Stack,
  Switch,
  Text,
  TextField,
  useWidthRange,
} from '../../../../kit';
import { CLIP_NAME_MAX_LENGTH } from '@semaphore-chat/shared';
import { defaultClipName, useClipActions } from '../../../../data/clips';
import { useBufferedSeconds, useNotRecording } from '../../../../data/replayTrim';
import { formatPlaybackTime } from '../../../../utils/format';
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

export interface CaptureResultProps {
  name: string;
  clipId?: string;
  /** Saved to the library, but not posted: why. */
  error?: string;
  /** The connection dropped and the clip isn't in the library: its end may never be heard. */
  lost?: boolean;
}

/** The capture queued: being made, or saved with the switch that shows it on the profile. */
export function CaptureResult({ name, clipId, error, lost = false }: CaptureResultProps): JSX.Element {
  const { togglePublic } = useClipActions();
  const [isPublic, setPublic] = useState(false);
  if (clipId === undefined) {
    if (lost) {
      return (
        <Alert severity="warning">
          {"The connection dropped, so we can't tell if your clip is done. Check your library in Settings, under Clips."}
        </Alert>
      );
    }
    return (
      <Stack direction="row" gap="sm">
        <Spinner label="Making your clip" />
        <Stack gap="xs" fill>
          <Text as="p">{"Making your clip. We'll let you know when it's saved."}</Text>
        </Stack>
      </Stack>
    );
  }
  return (
    <Stack gap="md">
      {error !== undefined && <Alert severity="warning">{error}</Alert>}
      <Stack gap="xs">
        <Text variant="name" as="p">
          Recording saved
        </Text>
        <Text tone="secondary" as="p">
          <span style={{ overflowWrap: 'anywhere' }}>{name}</span>
        </Text>
      </Stack>
      <Switch
        label="Visible on profile"
        checked={isPublic}
        onChange={(checked) => {
          setPublic(checked);
          void togglePublic(clipId, !checked).then((ok) => {
            if (!ok) setPublic(!checked);
          });
        }}
      />
    </Stack>
  );
}

/** "Recording. 4:12 buffered.", as the desktop dialog says above its choices. */
export function BufferLine({ seconds }: { seconds: number }): JSX.Element {
  return (
    <Stack direction="row" gap="xs">
      <ColourDot tone="positive" />
      <Text tone="secondary">{`Recording. ${formatPlaybackTime(seconds)} buffered.`}</Text>
    </Stack>
  );
}

export default function CaptureDialog({ open, communityId, onClose }: CaptureDialogProps): JSX.Element {
  const capture = useReplayCapture({ open, communityId, onClose });
  const encrypted = useEncryptedChats();
  const { customTrim, destination, duration, isCapturing, isDownloading } = capture;
  const busy = isCapturing || isDownloading;
  // A trim has no range until its preview arrives.
  const waitingForPreview = customTrim && capture.snapshotId === null;
  const preset = DURATION_PRESETS.find((p) => p.minutes === duration);
  const { job, close } = capture;
  const buffered = useBufferedSeconds(open);
  const notRecording = useNotRecording(open);
  // Custom Trim turned off keeps its range and snapshot, out of sight, as the desktop dialog does
  const [kept, setKept] = useState(false);
  // A previewed preset starts a new trim
  const [trimRun, setTrimRun] = useState(0);
  const keptTrim = kept && !notRecording;
  useEffect(() => {
    if (open) setKept(false);
  }, [open]);
  const phone = useWidthRange() === 'phone';
  const saved = job?.clipId !== undefined;
  return (
    <AdaptiveDialog
      open={open}
      onClose={job === null ? onClose : close}
      title="Capture Replay"
      size={customTrim && job === null ? 'lg' : 'md'}
      keepShape={customTrim || keptTrim}
      actions={
        job !== null ? (
          <Button variant="primary" onClick={close}>
            {saved ? 'Done' : 'Close'}
          </Button>
        ) : (
          <>
            <Button variant="ghost" disabled={busy} onClick={onClose}>
              Cancel
            </Button>
            <Button
              variant="primary"
              startIcon={<Icon name="Video" size="sm" />}
              loading={busy}
              disabled={waitingForPreview || notRecording}
              onClick={() => void capture.capture()}
            >
              {isDownloading ? 'Downloading...' : isCapturing ? 'Capturing...' : 'Capture'}
            </Button>
          </>
        )
      }
    >
      {job !== null && <CaptureResult name={job.name} clipId={job.clipId} error={job.error} lost={job.lost} />}
      {/* Kept while the clip is made: one that fails comes back to the same trim */}
      {!saved && (
      <div hidden={job !== null}>
      <Stack gap="lg">
        <Stack gap="sm">
          {buffered !== undefined && <BufferLine seconds={buffered} />}
          <RadioGroup
            label="How much time would you like to capture?"
            appearance="tiles"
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
          {/* A phone is too narrow for both labels side by side */}
          <Stack direction={phone ? 'column' : 'row'} gap="sm">
            {!customTrim && (
              <Stack gap="xs" fill={!phone}>
                <Button
                  variant="text"
                  fullWidth
                  startIcon={<Icon name="Play" size="sm" />}
                  disabled={busy}
                  // The trim, started at this length: the same preview, snapshot and rate limit
                  onClick={() => {
                    capture.setTrimSeconds(duration * 60);
                    capture.setSnapshotId(null);
                    capture.setCustomTrim(true);
                    setTrimRun((run) => run + 1);
                  }}
                >
                  {`Preview last ${preset?.label}`}
                </Button>
              </Stack>
            )}
            <Stack gap="xs" fill={!phone}>
              <Button
                variant={customTrim ? 'primary' : 'soft'}
                startIcon={<Icon name="Scissors" size="sm" />}
                aria-pressed={customTrim}
                fullWidth
                disabled={busy}
                onClick={() => {
                  // A new preview gives its own range and snapshot; a kept one is shown again as it was
                  if (customTrim) {
                    setKept(capture.snapshotId !== null);
                  } else if (!keptTrim) {
                    capture.setTrimSeconds(60);
                    capture.setSnapshotId(null);
                  }
                  capture.setCustomTrim(!customTrim);
                }}
              >
                {customTrim ? 'Custom Trim (Active)' : 'Custom Trim'}
              </Button>
            </Stack>
          </Stack>
          {(customTrim || keptTrim) && (
            <div hidden={!customTrim}>
              <ReplayTrim
                key={trimRun}
                initialSeconds={capture.trimSeconds}
                onRangeChange={capture.setRange}
                onSnapshotChange={capture.setSnapshotId}
                paused={job !== null || !customTrim}
              />
            </div>
          )}
        </Stack>
        {destination !== 'download' && (
          <TextField
            label="Clip name"
            value={capture.name}
            onChange={capture.setName}
            placeholder={defaultClipName(new Date())}
            maxLength={CLIP_NAME_MAX_LENGTH}
            disabled={busy}
          />
        )}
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
            helper={
              !capture.dmsLoading && capture.dms.length === 0
                ? 'You have no conversations yet.'
                : capture.dms.some((dm) => encrypted(dm.id))
                  ? CLIPS_NOT_ENCRYPTED
                  : undefined
            }
            options={capture.dms.map((dm) => ({
              value: dm.id,
              label: dm.members.map((m) => m.user.username).join(', '),
              disabled: encrypted(dm.id),
            }))}
          />
        )}
        {!customTrim && (
          <Text variant="meta" tone="secondary" as="p">
            {`Note: The replay will be captured from your current screen share buffer. Make sure you've been sharing your screen for at least ${preset?.label} to capture the full duration.`}
          </Text>
        )}
      </Stack>
      </div>
      )}
    </AdaptiveDialog>
  );
}
