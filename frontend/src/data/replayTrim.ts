/**
 * The replay trim's preview: the buffer's snapshot (and its warm-up retries), the video element that plays it, the
 * playback controls and the selected range. Shared by the classic `TrimPreview` and the new design's trim; each draws
 * its own controls around it. The `<video>` element takes `videoRef`.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { ServerEvents } from '@semaphore-chat/shared';
import { getApiUrl } from '../config/env';
import { livekitControllerGetSessionInfoOptions } from '../api-client/@tanstack/react-query.gen';
import { livekitControllerCreatePreviewSnapshot } from '../api-client/sdk.gen';
import type { ReplaySnapshotResponseDto } from '../api-client/types.gen';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { logger } from '../utils/logger';
import { replayErrorMessage } from '../utils/replayRequest';

/** The backend's 400 while the buffer has no footage yet (replay-passthrough.service warmingUp) */
const WARMING_UP_MESSAGE = 'still warming up';
/** Automatic warm-up re-snapshots, one per 5 s poll: 2 minutes */
const MAX_WARMUP_SNAPSHOTS = 24;

export interface UseReplayTrimOptions {
  onRangeChange: (startSeconds: number, endSeconds: number) => void;
  /** The preview snapshot the range is relative to (sent with the capture),
   * or null while there is none. */
  onSnapshotChange?: (snapshotId: string | null) => void;
}

export function useReplayTrim({ onRangeChange, onSnapshotChange }: UseReplayTrimOptions) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [loopEnabled, setLoopEnabled] = useState(false);

  // Trim range state
  const [startTime, setStartTime] = useState(0);
  const [endTime, setEndTime] = useState(60);

  const isInitializedRef = useRef(false);

  // Refs to avoid stale closures in event handlers
  const startTimeRef = useRef(startTime);
  const endTimeRef = useRef(endTime);
  const loopEnabledRef = useRef(loopEnabled);

  // Keep refs in sync with state
  useEffect(() => {
    startTimeRef.current = startTime;
  }, [startTime]);

  useEffect(() => {
    endTimeRef.current = endTime;
  }, [endTime]);

  useEffect(() => {
    loopEnabledRef.current = loopEnabled;
  }, [loopEnabled]);

  // Snapshot maxDuration so the timeline doesn't shift while the user is trimming.
  // Only updated on initial load or when the user clicks "Refresh segments".
  const [maxDuration, setMaxDuration] = useState(0);

  const {
    data: sessionInfo,
    dataUpdatedAt: sessionInfoUpdatedAt,
    isLoading: sessionLoading,
    refetch: refetchSessionInfo,
  } = useQuery({
    ...livekitControllerGetSessionInfoOptions(),
    staleTime: 0, // Always refetch on mount
    refetchOnWindowFocus: false, // Don't refetch when user returns to tab (would shift timeline)
    // The recorder's first chunk can land after the one-shot
    // egressSegmentsReady event, so poll until the preview has a snapshot
    // with some time in it; after that, the preview is driven by Refresh.
    refetchInterval: (query) =>
      query.state.data?.hasActiveSession && !isInitializedRef.current && !autoStoppedRef.current
        ? 5_000
        : false,
  });

  // The preview is a snapshot of the buffer (one MP4 played by a plain
  // <video>).
  const [snapshot, setSnapshot] = useState<ReplaySnapshotResponseDto | null>(null);
  const [snapshotRequest, setSnapshotRequest] = useState(0);

  // Listen for WebSocket push when segments become available (initial load only)
  useServerEvent(ServerEvents.EGRESS_SEGMENTS_READY, useCallback(() => {
    if (!isInitializedRef.current) {
      refetchSessionInfo();
    }
  }, [refetchSessionInfo]));

  // Whether the latest snapshot request has answered (with a snapshot or an error)
  const snapshotSettledRef = useRef(false);
  // Automatic re-snapshots only cover a warming buffer: stop on any other
  // failure (manual Retry resumes) and after MAX_WARMUP_SNAPSHOTS tries.
  const autoStoppedRef = useRef(false);
  const autoCountRef = useRef(0);
  const autoRequestRef = useRef(false);

  // Still warming up (the last snapshot had no time in it, or failed) and the
  // buffer now has some: take a fresh snapshot. Checked on each session-info
  // answer, so at most once per poll.
  useEffect(() => {
    if (
      !isInitializedRef.current &&
      snapshotSettledRef.current &&
      !autoStoppedRef.current &&
      sessionInfo?.totalDurationSeconds
    ) {
      if (autoCountRef.current >= MAX_WARMUP_SNAPSHOTS) {
        autoStoppedRef.current = true;
        return;
      }
      autoCountRef.current += 1;
      autoRequestRef.current = true;
      setSnapshotRequest((n) => n + 1);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionInfoUpdatedAt]);

  // Take a snapshot on open and on "Refresh segments"
  useEffect(() => {
    let cancelled = false;
    snapshotSettledRef.current = false;
    const isAuto = autoRequestRef.current;
    autoRequestRef.current = false;
    if (!isAuto) {
      // Opened or asked by the user: automatic warm-up retries start afresh
      const wasStopped = autoStoppedRef.current;
      autoStoppedRef.current = false;
      autoCountRef.current = 0;
      if (wasStopped && snapshotRequest > 0) refetchSessionInfo();
      setIsLoading(true);
      setError(null);
    }
    livekitControllerCreatePreviewSnapshot({ throwOnError: true })
      .then(({ data }) => {
        if (cancelled) return;
        snapshotSettledRef.current = true;
        // The buffer's length is a sum of chunk lengths, with a fraction. A capture takes whole seconds and none
        // past the end, and the range and its sliders start from this.
        const newMax = Math.floor(data.durationSeconds);
        // A new snapshot replaces whatever the old one's player reported
        setError(null);
        if (newMax === 0) {
          // Under a second: still warming up, nothing to trim; the next snapshot initializes
          onSnapshotChange?.(null);
          setSnapshot(null);
          setMaxDuration(0);
          isInitializedRef.current = false;
          return;
        }
        setSnapshot(data);
        onSnapshotChange?.(data.snapshotId);
        setMaxDuration(newMax);
        if (!isInitializedRef.current) {
          // Default to last 60 seconds or full buffer if less
          const defaultStart = Math.max(0, newMax - 60);
          setStartTime(defaultStart);
          setEndTime(newMax);
          onRangeChange(defaultStart, newMax);
          isInitializedRef.current = true;
        } else {
          // A new snapshot covers a later stretch: keep the selection's length,
          // ending at the new end
          const length = Math.min(endTimeRef.current - startTimeRef.current, newMax);
          const newStart = Math.max(0, newMax - length);
          setStartTime(newStart);
          setEndTime(newMax);
          onRangeChange(newStart, newMax);
        }
      })
      .catch((err: unknown) => {
        if (cancelled) return;
        snapshotSettledRef.current = true;
        logger.error('Replay snapshot failed:', err);
        const message = replayErrorMessage(err, 'Could not load the video preview. Please try again.');
        // Only the backend's "still warming up" 400 is worth retrying by itself
        if (!message.includes(WARMING_UP_MESSAGE)) autoStoppedRef.current = true;
        setError(message);
        setIsLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [snapshotRequest]);

  // Play the snapshot (range requests, cookie auth)
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !snapshot) return;
    const handleLoadedMetadata = () => {
      setIsLoading(false);
      video.currentTime = startTimeRef.current;
      setCurrentTime(startTimeRef.current);
    };
    const handleError = () => {
      setError('Could not load the video preview. Please try again.');
      setIsLoading(false);
    };
    video.addEventListener('loadedmetadata', handleLoadedMetadata);
    video.addEventListener('error', handleError);
    video.src = getApiUrl(`/livekit/replay/preview/snapshot/${snapshot.snapshotId}`);
    return () => {
      video.removeEventListener('loadedmetadata', handleLoadedMetadata);
      video.removeEventListener('error', handleError);
      video.removeAttribute('src');
      video.load();
    };
  }, [snapshot]);

  // Handle video time update - constrain to selection
  // This effect depends on isLoading so it runs once the video is loaded
  useEffect(() => {
    const video = videoRef.current;
    if (!video || isLoading) return; // Wait until the video is loaded

    logger.dev('Attaching timeupdate listener to video element');

    const handleTimeUpdate = () => {
      const time = video.currentTime;

      // Update current time on every frame for smooth playhead movement
      setCurrentTime(time);

      // Stop or loop at end of selection - use refs for current values
      // Add small buffer (0.1s) to avoid race conditions with ref updates
      if (time >= endTimeRef.current - 0.1) {
        if (loopEnabledRef.current) {
          logger.dev('Looping back to start:', startTimeRef.current);
          video.currentTime = startTimeRef.current;
        } else {
          video.pause();
          setIsPlaying(false);
        }
      }
    };

    video.addEventListener('timeupdate', handleTimeUpdate);
    return () => {
      logger.dev('Removing timeupdate listener');
      video.removeEventListener('timeupdate', handleTimeUpdate);
    };
  }, [isLoading]); // Re-attach when loading completes

  // Playback controls with video readiness checks
  const handlePlaySelection = () => {
    if (!videoRef.current || videoRef.current.readyState < 2) return;
    videoRef.current.currentTime = startTime;
    videoRef.current.play().catch((err) => {
      logger.error('Failed to play:', err);
    });
    setIsPlaying(true);
  };

  const handleTogglePlay = () => {
    if (!videoRef.current || videoRef.current.readyState < 2) return;
    if (isPlaying) {
      videoRef.current.pause();
      setIsPlaying(false);
    } else {
      videoRef.current.play().catch((err) => {
        logger.error('Failed to play:', err);
      });
      setIsPlaying(true);
    }
  };

  const handleJumpToStart = () => {
    if (!videoRef.current || videoRef.current.readyState < 2) return;
    videoRef.current.currentTime = startTime;
    setCurrentTime(startTime);
  };

  const handleJumpToEnd = () => {
    if (!videoRef.current || videoRef.current.readyState < 2) return;
    videoRef.current.currentTime = Math.max(startTime, endTime - 1);
    setCurrentTime(endTime - 1);
  };

  // A trim is at least a second long: the start stops short of the end, and the end of the start.
  const setStart = useCallback(
    (seconds: number) => {
      const newStart = Math.max(0, Math.min(seconds, endTime - 1));
      setStartTime(newStart);
      onRangeChange(newStart, endTime);
      if (videoRef.current && currentTime < newStart) {
        videoRef.current.currentTime = newStart;
      }
    },
    [endTime, currentTime, onRangeChange]
  );

  const setEnd = useCallback(
    (seconds: number) => {
      const newEnd = Math.min(maxDuration, Math.max(seconds, startTime + 1));
      setEndTime(newEnd);
      onRangeChange(startTime, newEnd);
    },
    [maxDuration, startTime, onRangeChange]
  );

  // Seeks the preview to a time in the buffer
  const seek = useCallback(
    (seconds: number) => {
      if (!videoRef.current || videoRef.current.readyState < 2) return;
      const time = Math.max(0, Math.min(maxDuration, seconds));
      videoRef.current.currentTime = time;
      setCurrentTime(time);
    },
    [maxDuration]
  );

  const resnapshot = useCallback(() => setSnapshotRequest((n) => n + 1), []);

  // Retry loading the preview after an error: a fresh snapshot (the old one
  // may have expired or been tidied away on the server).
  const handleRetry = useCallback(() => {
    setError(null);
    setIsLoading(true);
    setSnapshotRequest((n) => n + 1);
  }, []);

  // Refresh segments: a fresh snapshot. This is the ONLY path that updates
  // maxDuration after initialization, so the timeline stays stable while the
  // user is actively trimming.
  const handleRefreshSegments = useCallback(() => {
    setSnapshotRequest((n) => n + 1);
  }, []);

  return {
    videoRef,
    sessionLoading,
    hasActiveSession: !!sessionInfo?.hasActiveSession,
    isLoading,
    error,
    isPlaying,
    currentTime,
    loopEnabled,
    setLoopEnabled,
    startTime,
    endTime,
    maxDuration,
    setStart,
    setEnd,
    seek,
    playSelection: handlePlaySelection,
    togglePlay: handleTogglePlay,
    jumpToStart: handleJumpToStart,
    jumpToEnd: handleJumpToEnd,
    retry: handleRetry,
    refresh: handleRefreshSegments,
    resnapshot,
  };
}
