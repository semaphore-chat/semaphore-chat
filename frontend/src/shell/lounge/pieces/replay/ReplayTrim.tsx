/**
 * The capture dialog's custom trim (`useReplayTrim`): the buffer's snapshot in a video box, its playback controls,
 * and the range on the kit's TrimTimeline, one second apart at the least.
 */
import { useEffect, type JSX } from 'react';
import { Alert, Button, IconButton, Stack, Text, TrimTimeline, VideoPreview } from '../../../../kit';
import { trimWaiting, useReplayTrim, type UseReplayTrimOptions } from '../../../../data/replayTrim';
import { formatPlaybackTime } from '../../../../utils/format';

/** `paused`: kept, out of sight, while its clip is made. */
export function ReplayTrim({ paused = false, ...props }: UseReplayTrimOptions & { paused?: boolean }): JSX.Element {
  const trim = useReplayTrim(props);
  const { pause } = trim;
  useEffect(() => {
    if (paused) pause();
  }, [paused, pause]);
  return <ReplayTrimView trim={trim} />;
}

/** The trim drawn from its state (stories drive it with a fake). */
export function ReplayTrimView({ trim }: { trim: ReturnType<typeof useReplayTrim> }): JSX.Element {
  const { error, maxDuration, sessionLoading } = trim;
  if (!sessionLoading) {
    if (!trim.hasActiveSession) {
      return <Alert severity="info">No replay yet. Start screen sharing to record a replay.</Alert>;
    }
    if (maxDuration === 0 && error) {
      return (
        <Alert severity="warning" action={{ label: 'Retry', onClick: trim.resnapshot }}>
          {error}
        </Alert>
      );
    }
    if (trim.nothingRecorded) {
      return <Alert severity="info">Getting your replay ready — keep sharing your screen for a few seconds.</Alert>;
    }
  }
  // One box from the moment the trim opens, so nothing jumps and the wait is announced once
  return (
    <Stack gap="sm">
      <VideoPreview
        label="Replay buffer preview"
        videoRef={trim.videoRef}
        busy={trimWaiting(trim)}
        busyLabel={trim.isSlow ? 'Still loading, this is taking longer than usual' : 'Loading preview'}
      >
        {error && !sessionLoading ? (
          <Alert severity="danger" action={{ label: 'Retry', onClick: trim.retry }}>
            {error}
          </Alert>
        ) : undefined}
      </VideoPreview>
      {!sessionLoading && maxDuration > 0 && <TrimControls trim={trim} />}
    </Stack>
  );
}

function TrimControls({ trim }: { trim: ReturnType<typeof useReplayTrim> }): JSX.Element {
  const { maxDuration, startTime, endTime, loopEnabled } = trim;
  return (
    <>
      <Stack direction="row" gap="xs" wrap>
        <IconButton icon="SkipBack" label="Jump to start of selection" variant="ghost" onClick={trim.jumpToStart} />
        <IconButton
          icon={trim.isPlaying ? 'Pause' : 'Play'}
          label={trim.isPlaying ? 'Pause playback' : 'Play video'}
          variant="ghost"
          onClick={trim.togglePlay}
        />
        <IconButton icon="RotateCcw" label="Play selection from start" variant="soft" onClick={trim.playSelection} />
        <IconButton icon="SkipForward" label="Jump to end of selection" variant="ghost" onClick={trim.jumpToEnd} />
        <Button
          size="sm"
          variant={loopEnabled ? 'primary' : 'soft'}
          aria-pressed={loopEnabled}
          aria-label="Loop playback"
          onClick={() => trim.setLoopEnabled(!loopEnabled)}
        >
          {loopEnabled ? 'Loop ON' : 'Loop OFF'}
        </Button>
        <IconButton icon="RefreshCw" label="Refresh preview" variant="ghost" onClick={trim.refresh} />
      </Stack>
      <Stack gap="xs">
        <Text variant="name" as="h3">
          Trim the clip
        </Text>
        <TrimTimeline
          max={maxDuration}
          start={startTime}
          end={endTime}
          onStartChange={trim.setStart}
          onEndChange={trim.setEnd}
          // With no picture to seek, a press moves the nearer handle
          onSeek={trim.error ? undefined : trim.seek}
          playhead={trim.error || trim.isLoading ? undefined : trim.currentTime}
          formatValue={formatPlaybackTime}
          hint={`Drag the green and red handles, or use the arrow keys, to set the clip. Buffer: ${formatPlaybackTime(maxDuration)} total`}
        />
      </Stack>
    </>
  );
}
