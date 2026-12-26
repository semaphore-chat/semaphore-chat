/**
 * The capture dialog's custom trim (`useReplayTrim`, shared with the old `TrimPreview`): the buffer's snapshot in a
 * video box, its playback controls, and the range as a Start and an End slider, one second apart at the least.
 */
import { useEffect, type JSX } from 'react';
import { Alert, IconButton, Slider, Stack, Switch, Text, VideoPreview } from '../../../../kit';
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
      return <Alert severity="warning">No replay yet. Start screen sharing to record a replay.</Alert>;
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
  const { maxDuration, startTime, endTime } = trim;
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
        <IconButton icon="RotateCcw" label="Play selection from start" variant="ghost" onClick={trim.playSelection} />
        <IconButton icon="SkipForward" label="Jump to end of selection" variant="ghost" onClick={trim.jumpToEnd} />
        <IconButton icon="RefreshCw" label="Refresh segments" variant="ghost" onClick={trim.refresh} />
      </Stack>
      <Switch label="Loop playback" checked={trim.loopEnabled} onChange={trim.setLoopEnabled} />
      <Slider
        label="Start"
        min={0}
        max={maxDuration}
        value={startTime}
        onChange={trim.setStart}
        formatValue={formatPlaybackTime}
      />
      <Slider
        label="End"
        min={0}
        max={maxDuration}
        value={endTime}
        onChange={trim.setEnd}
        formatValue={formatPlaybackTime}
      />
      <Text variant="meta" tone="secondary">
        {`Selected ${formatPlaybackTime(endTime - startTime)} of ${formatPlaybackTime(maxDuration)}`}
      </Text>
    </>
  );
}
