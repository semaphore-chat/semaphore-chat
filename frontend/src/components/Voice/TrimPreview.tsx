import React, { useRef, useEffect, useState, useCallback } from 'react';
import {
  Box,
  CircularProgress,
  Alert,
  IconButton,
  Chip,
  Tooltip,
  Button,
} from '@mui/material';
import {
  PlayArrow,
  Pause,
  Replay,
  SkipPrevious,
  SkipNext,
  Refresh,
} from '@mui/icons-material';
import { getApiUrl } from '../../config/env';
import { useQuery } from '@tanstack/react-query';
import { ServerEvents } from '@semaphore-chat/shared';
import { livekitControllerGetSessionInfoOptions } from '../../api-client/@tanstack/react-query.gen';
import { livekitControllerCreatePreviewSnapshot } from '../../api-client/sdk.gen';
import type { ReplaySnapshotResponseDto } from '../../api-client/types.gen';
import { useServerEvent } from '../../socket-hub/useServerEvent';
import { logger } from '../../utils/logger';
import { replayErrorMessage } from '../../utils/replayRequest';
import { useResponsive } from '../../hooks/useResponsive';
import TrimTimeline from './TrimTimeline';

interface TrimPreviewProps {
  onRangeChange: (startSeconds: number, endSeconds: number) => void;
  /** The preview snapshot the range is relative to (sent with the capture),
   * or null while there is none. */
  onSnapshotChange?: (snapshotId: string | null) => void;
}

/** The backend's 400 while the buffer has no footage yet (replay-passthrough.service warmingUp) */
const WARMING_UP_MESSAGE = 'still warming up';
/** Automatic warm-up re-snapshots, one per 5 s poll: 2 minutes */
const MAX_WARMUP_SNAPSHOTS = 24;

export const TrimPreview: React.FC<TrimPreviewProps> = ({ onRangeChange, onSnapshotChange }) => {
  const { isMobile } = useResponsive();

  const videoRef = useRef<HTMLVideoElement>(null);
  const timelineRef = useRef<HTMLDivElement>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [loopEnabled, setLoopEnabled] = useState(false);

  // Trim range state
  const [startTime, setStartTime] = useState(0);
  const [endTime, setEndTime] = useState(60);
  const [isDragging, setIsDragging] = useState<'start' | 'end' | null>(null);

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
        const newMax = data.durationSeconds;
        // A new snapshot replaces whatever the old one's player reported
        setError(null);
        setSnapshot(data);
        onSnapshotChange?.(data.snapshotId);
        setMaxDuration(newMax);
        if (!isInitializedRef.current) {
          // Default to last 60 seconds or full buffer if less
          const defaultStart = Math.max(0, newMax - 60);
          setStartTime(defaultStart);
          setEndTime(newMax);
          onRangeChange(defaultStart, newMax);
          // An empty buffer is still warming up: the next snapshot initializes
          isInitializedRef.current = newMax > 0;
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

  // Timeline drag handlers
  const handleTimelineMouseDown = useCallback(
    (e: React.MouseEvent, handle: 'start' | 'end') => {
      e.preventDefault();
      setIsDragging(handle);
    },
    []
  );

  const handleTimelineMouseMove = useCallback(
    (e: MouseEvent) => {
      if (!isDragging || !timelineRef.current) return;

      const rect = timelineRef.current.getBoundingClientRect();
      const x = Math.max(0, Math.min(e.clientX - rect.left, rect.width));
      const percentage = x / rect.width;
      const newTime = Math.round(percentage * maxDuration); // 1-second precision

      if (isDragging === 'start') {
        const newStart = Math.min(newTime, endTime - 1);
        setStartTime(newStart);
        onRangeChange(newStart, endTime);
        if (videoRef.current && currentTime < newStart) {
          videoRef.current.currentTime = newStart;
        }
      } else {
        const newEnd = Math.max(newTime, startTime + 1);
        setEndTime(newEnd);
        onRangeChange(startTime, newEnd);
      }
    },
    [isDragging, maxDuration, startTime, endTime, currentTime, onRangeChange]
  );

  const handleTimelineMouseUp = useCallback(() => {
    setIsDragging(null);
  }, []);

  useEffect(() => {
    if (isDragging) {
      window.addEventListener('mousemove', handleTimelineMouseMove);
      window.addEventListener('mouseup', handleTimelineMouseUp);
      return () => {
        window.removeEventListener('mousemove', handleTimelineMouseMove);
        window.removeEventListener('mouseup', handleTimelineMouseUp);
      };
    }
  }, [isDragging, handleTimelineMouseMove, handleTimelineMouseUp]);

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

  // Click on timeline to seek (anywhere on the timeline, not just within selection)
  const handleTimelineClick = (e: React.MouseEvent) => {
    if (!timelineRef.current || !videoRef.current || isDragging) return;
    if (videoRef.current.readyState < 2) return;

    const rect = timelineRef.current.getBoundingClientRect();
    const x = e.clientX - rect.left;
    if (x < 0 || x > rect.width) return;

    const percentage = x / rect.width;
    const clickTime = Math.max(0, Math.min(maxDuration, percentage * maxDuration));
    videoRef.current.currentTime = clickTime;
    setCurrentTime(clickTime);
  };

  if (sessionLoading) {
    return (
      <Box display="flex" justifyContent="center" py={4}>
        <CircularProgress size={32} />
      </Box>
    );
  }

  if (!sessionInfo?.hasActiveSession) {
    return (
      <Alert severity="warning" sx={{ mt: 2 }}>
        No replay yet. Start screen sharing to record a replay.
      </Alert>
    );
  }

  if (maxDuration === 0) {
    if (error) {
      return (
        <Alert
          severity="warning"
          sx={{ mt: 2 }}
          action={
            <Button color="inherit" size="small" onClick={() => setSnapshotRequest((n) => n + 1)}>
              Retry
            </Button>
          }
        >
          {error}
        </Alert>
      );
    }
    return (
      <Alert severity="info" sx={{ mt: 2 }}>
        Getting your replay ready — keep sharing your screen for a few seconds.
      </Alert>
    );
  }

  return (
    <Box sx={{ mt: 2 }}>
      {/* Large Video Preview */}
      <Box
        sx={{
          position: 'relative',
          backgroundColor: 'black',
          borderRadius: 1,
          overflow: 'hidden',
          mb: 2,
        }}
      >
        {isLoading && (
          <Box
            sx={{
              position: 'absolute',
              top: '50%',
              left: '50%',
              transform: 'translate(-50%, -50%)',
              zIndex: 1,
            }}
          >
            <CircularProgress />
          </Box>
        )}
        {error && (
          <Alert
            severity="error"
            sx={{ m: 1 }}
            action={
              <Button color="inherit" size="small" onClick={handleRetry}>
                Retry
              </Button>
            }
          >
            {error}
          </Alert>
        )}
        {/* eslint-disable-next-line jsx-a11y/media-has-caption -- live replay-buffer preview of a voice session; no caption track exists for it */}
        <video
          ref={videoRef}
          style={{
            width: '100%',
            height: isMobile ? 'auto' : 'calc(90vh - 350px)', // Auto height on mobile
            minHeight: isMobile ? '200px' : '400px',
            maxHeight: isMobile ? '40vh' : '70vh',
            objectFit: 'contain',
            display: 'block',
          }}
          crossOrigin="use-credentials"
          aria-label="Replay buffer preview"
        />
      </Box>

      {/* Playback Controls */}
      <Box
        sx={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
          gap: 1,
          mb: 2,
        }}
      >
        <Tooltip title="Jump to start">
          <IconButton onClick={handleJumpToStart} size="small" aria-label="Jump to start of selection">
            <SkipPrevious />
          </IconButton>
        </Tooltip>
        <Tooltip title={isPlaying ? 'Pause' : 'Play'}>
          <IconButton onClick={handleTogglePlay} size="small" aria-label={isPlaying ? 'Pause playback' : 'Play video'}>
            {isPlaying ? <Pause /> : <PlayArrow />}
          </IconButton>
        </Tooltip>
        <Tooltip title="Play selection from start">
          <IconButton onClick={handlePlaySelection} color="primary" aria-label="Play selection from start">
            <Replay />
          </IconButton>
        </Tooltip>
        <Tooltip title="Jump to end">
          <IconButton onClick={handleJumpToEnd} size="small" aria-label="Jump to end of selection">
            <SkipNext />
          </IconButton>
        </Tooltip>
        <Chip
          label={loopEnabled ? 'Loop ON' : 'Loop OFF'}
          onClick={() => setLoopEnabled(!loopEnabled)}
          color={loopEnabled ? 'primary' : 'default'}
          size="small"
          sx={{ ml: 2 }}
          aria-checked={loopEnabled}
          role="switch"
          aria-label="Toggle loop playback"
        />
        <Tooltip title="Refresh segments">
          <IconButton onClick={handleRefreshSegments} size="small" aria-label="Refresh segments">
            <Refresh />
          </IconButton>
        </Tooltip>
      </Box>

      <TrimTimeline
        startTime={startTime}
        endTime={endTime}
        currentTime={currentTime}
        maxDuration={maxDuration}
        isMobile={isMobile}
        onTimelineMouseDown={handleTimelineMouseDown}
        onTimelineClick={handleTimelineClick}
        timelineRef={timelineRef}
      />
    </Box>
  );
};
