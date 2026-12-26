/**
 * The replay trim's preview: the buffer's snapshot (and its warm-up retries), the video element that plays it, the
 * playback controls and the selected range. The trim view draws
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
import { abortableDelay, replayErrorMessage } from '../utils/replayRequest';

/** The backend's 400 while the buffer has no footage yet (replay-passthrough.service warmingUp) */
const WARMING_UP_MESSAGE = 'still warming up';
/** Automatic warm-up re-snapshots, one per 5 s poll: 2 minutes */
const MAX_WARMUP_SNAPSHOTS = 24;
/** How long one snapshot request may take */
const SNAPSHOT_TIMEOUT_MS = 60_000;
/** The backend's 429 while it is still building this user's last one (replay-passthrough.service withSnapshotLock) */
const BEING_MADE_MESSAGE = 'already being made';
/** Quiet tries after that 429: 1 minute. The route allows 10 snapshots a minute. */
const BEING_MADE_WAIT_MS = 10_000;
const MAX_BEING_MADE_RETRIES = 6;
/** How long to wait for the answer to why the video failed */
const PROBE_TIMEOUT_MS = 10_000;
/** A seek or a stall shorter than this shows no loading view */
const BUFFERING_SPINNER_DELAY_MS = 150;
/** A wait longer than this says so */
export const SLOW_AFTER_MS = 10_000;
/** How long after the metadata (or the last bytes) the spinner waits for a frame: iOS holds the first seek back until a tap */
const FIRST_FRAME_TIMEOUT_MS = 5_000;

export const PREVIEW_FAILED_MESSAGE = 'Could not load the video preview. Please try again.';
export const PREVIEW_TOOK_TOO_LONG_MESSAGE = 'The preview took too long. Try again.';
export const PREVIEW_EXPIRED_MESSAGE = 'This replay preview has expired.';
export const PREVIEW_TOO_MANY_MESSAGE = 'Too many preview requests. Wait a minute, then try again.';
export const PREVIEW_NOT_READY_MESSAGE = 'The preview is still not ready. Try again.';

class SnapshotTimeoutError extends Error {}

const statusOf = (err: unknown) => (err as { statusCode?: unknown } | null)?.statusCode;

function snapshotErrorMessage(err: unknown): string {
  if (err instanceof SnapshotTimeoutError) return PREVIEW_TOOK_TOO_LONG_MESSAGE;
  const message = replayErrorMessage(err, PREVIEW_FAILED_MESSAGE);
  if (statusOf(err) === 429 && !message.includes(BEING_MADE_MESSAGE)) return PREVIEW_TOO_MANY_MESSAGE;
  return message;
}

/** Takes a snapshot, giving each request a time limit and waiting out one the server is still building. */
async function takeSnapshot(signal: AbortSignal): Promise<ReplaySnapshotResponseDto> {
  for (let retries = 0; ; retries += 1) {
    const request = new AbortController();
    let timedOut = false;
    const cancel = () => request.abort();
    signal.addEventListener('abort', cancel, { once: true });
    const timer = setTimeout(() => {
      timedOut = true;
      request.abort();
    }, SNAPSHOT_TIMEOUT_MS);
    try {
      const { data } = await livekitControllerCreatePreviewSnapshot({ throwOnError: true, signal: request.signal });
      return data;
    } catch (err) {
      if (timedOut) throw new SnapshotTimeoutError();
      const beingMade = statusOf(err) === 429 && replayErrorMessage(err, '').includes(BEING_MADE_MESSAGE);
      if (!beingMade || retries >= MAX_BEING_MADE_RETRIES) throw err;
    } finally {
      clearTimeout(timer);
      signal.removeEventListener('abort', cancel);
    }
    await abortableDelay(BEING_MADE_WAIT_MS, signal);
  }
}

/** A `<video>` error says nothing about why: ask for one byte of the snapshot. */
async function videoErrorMessage(url: string, request: AbortController): Promise<string> {
  const timer = setTimeout(() => request.abort(), PROBE_TIMEOUT_MS);
  try {
    const response = await fetch(url, {
      headers: { Range: 'bytes=0-0' },
      // A cached byte would hide that the snapshot has gone
      cache: 'no-store',
      credentials: 'include',
      signal: request.signal,
    });
    void response.body?.cancel();
    if (response.status === 404) return PREVIEW_EXPIRED_MESSAGE;
    if (response.status === 429) return PREVIEW_TOO_MANY_MESSAGE;
  } catch (err) {
    logger.dev('Replay preview probe failed:', err);
  } finally {
    clearTimeout(timer);
  }
  return PREVIEW_FAILED_MESSAGE;
}

/** Whether the preview's box has a picture on its way (not a failure, and not the "nothing recorded" line). */
export function trimWaiting(trim: {
  sessionLoading: boolean;
  hasActiveSession: boolean;
  nothingRecorded: boolean;
  error: string | null;
  maxDuration: number;
  isLoading: boolean;
  isBuffering: boolean;
}): boolean {
  if (trim.sessionLoading) return true;
  if (!trim.hasActiveSession || trim.nothingRecorded || trim.error) return false;
  return trim.maxDuration === 0 || trim.isLoading || trim.isBuffering;
}

/** How often the buffer's length is read again while the line counts (the server sends one about every 30 s). */
const BUFFER_POLL_MS = 30_000;
/** How far the line counts past the last answer, and the longest buffer (the desktop client's rule). */
const BUFFER_LEAD = 40;
const BUFFER_CAP = 600;

/** The server has said nothing is being recorded: there is nothing to capture. */
export function useNotRecording(enabled: boolean): boolean {
  const { data } = useQuery({ ...livekitControllerGetSessionInfoOptions(), enabled });
  return data?.hasActiveSession === false;
}

/** The seconds buffered now, counting up between the server's answers; undefined while nothing is recorded. */
export function useBufferedSeconds(enabled: boolean): number | undefined {
  const { data, dataUpdatedAt } = useQuery({
    ...livekitControllerGetSessionInfoOptions(),
    enabled,
    staleTime: 0,
    refetchOnWindowFocus: false,
    refetchInterval: BUFFER_POLL_MS,
  });
  const total = enabled && data?.hasActiveSession ? Math.floor(data.totalDurationSeconds ?? 0) : 0;
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (total <= 0) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1_000);
    return () => clearInterval(timer);
  }, [total, dataUpdatedAt]);
  if (total <= 0) return undefined;
  const ahead = Math.min(BUFFER_LEAD, Math.max(0, Math.floor((now - dataUpdatedAt) / 1000)));
  return Math.min(BUFFER_CAP, total + ahead);
}

export interface UseReplayTrimOptions {
  onRangeChange: (startSeconds: number, endSeconds: number) => void;
  /** The preview snapshot the range is relative to (sent with the capture),
   * or null while there is none. */
  onSnapshotChange?: (snapshotId: string | null) => void;
  /** How much of the buffer's end the first range takes (a previewed preset), in seconds. */
  initialSeconds?: number;
}

export function useReplayTrim({ onRangeChange, onSnapshotChange, initialSeconds = 60 }: UseReplayTrimOptions) {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  // The element as state too: it can mount after the snapshot has answered
  const [videoElement, setVideoElement] = useState<HTMLVideoElement | null>(null);
  const attachVideo = useCallback((element: HTMLVideoElement | null) => {
    videoRef.current = element;
    setVideoElement(element);
  }, []);
  // Until the first frame of a snapshot is there
  const [isLoading, setIsLoading] = useState(true);
  // A seek or a stall that has lasted long enough to show
  const [isBuffering, setIsBuffering] = useState(false);
  // The server's last snapshot had nothing in it yet
  const [warmingUp, setWarmingUp] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [loopEnabled, setLoopEnabled] = useState(false);

  // Trim range state
  const [startTime, setStartTime] = useState(0);
  const [endTime, setEndTime] = useState(60);

  const isInitializedRef = useRef(false);
  // Wall time of the current snapshot's 0, and whether the next one keeps the same footage selected (Retry)
  const bufferStartRef = useRef(0);
  const keepRangeRef = useRef(false);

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

  // Automatic re-snapshots only cover a warming buffer: stop on any other
  // failure (manual Retry resumes) and after MAX_WARMUP_SNAPSHOTS tries.
  const autoStoppedRef = useRef(false);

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
        // Nothing else will ask again: say so, with Retry (the server's own reason stays if it gave one)
        setError((current) => current ?? PREVIEW_NOT_READY_MESSAGE);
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
    const request = new AbortController();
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
      setWarmingUp(false);
    }
    takeSnapshot(request.signal)
      .then((data) => {
        if (request.signal.aborted) return;
        snapshotSettledRef.current = true;
        // The buffer's length is a sum of chunk lengths, with a fraction. A capture takes whole seconds and none
        // past the end, and the range and its sliders start from this.
        const newMax = Math.floor(data.durationSeconds);
        // A new snapshot replaces whatever the old one's player reported
        setError(null);
        setWarmingUp(newMax === 0);
        if (newMax === 0) {
          // Under a second: still warming up, nothing to trim; the next snapshot initializes
          onSnapshotChange?.(null);
          setSnapshot(null);
          setMaxDuration(0);
          isInitializedRef.current = false;
          return;
        }
        // With the snapshot, not only in the effect that plays it: after an error nothing else keeps the box waiting
        setIsLoading(true);
        setSnapshot(data);
        onSnapshotChange?.(data.snapshotId);
        setMaxDuration(newMax);
        // How far the buffer's start has moved since the last snapshot
        const bufferStart = new Date(data.bufferStartTime).getTime();
        const moved = (bufferStart - bufferStartRef.current) / 1000;
        bufferStartRef.current = bufferStart;
        const keepRange = keepRangeRef.current;
        keepRangeRef.current = false;
        if (!isInitializedRef.current) {
          // Default to the last `initialSeconds` or the full buffer if less
          const defaultStart = Math.max(0, newMax - initialSeconds);
          setStartTime(defaultStart);
          setEndTime(newMax);
          onRangeChange(defaultStart, newMax);
          isInitializedRef.current = true;
        } else {
          const clamp = (seconds: number) => Math.max(0, Math.min(Math.round(seconds), newMax));
          // Retry: the same footage, as far as the buffer still has it
          let newStart = clamp(startTimeRef.current - moved);
          let newEnd = clamp(endTimeRef.current - moved);
          // Refresh, or none of it is left (a later share's buffer holds none either): a new snapshot covers
          // a later stretch, so keep the selection's length, ending at the new end
          if (!keepRange || newEnd - newStart < 1) {
            newStart = Math.max(0, newMax - (endTimeRef.current - startTimeRef.current));
            newEnd = newMax;
          }
          setStartTime(newStart);
          setEndTime(newEnd);
          onRangeChange(newStart, newEnd);
        }
      })
      .catch((err: unknown) => {
        if (request.signal.aborted) return;
        snapshotSettledRef.current = true;
        logger.error('Replay snapshot failed:', err);
        const message = snapshotErrorMessage(err);
        // Only the backend's "still warming up" 400 is worth retrying by itself
        if (!message.includes(WARMING_UP_MESSAGE)) autoStoppedRef.current = true;
        setError(message);
        setIsLoading(false);
      });
    return () => request.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [snapshotRequest]);

  // Play the snapshot (range requests, cookie auth)
  useEffect(() => {
    const video = videoElement;
    if (!video || !snapshot) return;
    setIsLoading(true);
    const url = getApiUrl(`/livekit/replay/preview/snapshot/${snapshot.snapshotId}`);
    const probe = new AbortController();
    let gone = false;
    let spinnerTimer: ReturnType<typeof setTimeout> | undefined;
    let firstFrameTimer: ReturnType<typeof setTimeout> | undefined;
    const startWaiting = () => {
      spinnerTimer ??= setTimeout(() => setIsBuffering(true), BUFFERING_SPINNER_DELAY_MS);
    };
    const stopWaiting = () => {
      clearTimeout(spinnerTimer);
      spinnerTimer = undefined;
      setIsBuffering(false);
    };
    // There is something to show, or to press Play on. While a newer snapshot is being asked for, this one's
    // video says nothing about that load.
    const handleReady = () => {
      clearTimeout(firstFrameTimer);
      firstFrameTimer = undefined;
      stopWaiting();
      if (snapshotSettledRef.current) setIsLoading(false);
    };
    // Gives up on a frame once the browser has stopped asking for it (iOS): a slow load is still loading
    const awaitFirstFrame = () => {
      clearTimeout(firstFrameTimer);
      firstFrameTimer = setTimeout(() => {
        if (video.networkState === HTMLMediaElement.NETWORK_LOADING && video.readyState < 2) awaitFirstFrame();
        else handleReady();
      }, FIRST_FRAME_TIMEOUT_MS);
    };
    const handleLoadedMetadata = () => {
      video.currentTime = startTimeRef.current;
      setCurrentTime(startTimeRef.current);
      awaitFirstFrame();
    };
    const handleProgress = () => {
      if (firstFrameTimer !== undefined) awaitFirstFrame();
    };
    const handleError = () => {
      clearTimeout(firstFrameTimer);
      stopWaiting();
      setIsPlaying(false);
      setIsLoading(true);
      void videoErrorMessage(url, probe).then((message) => {
        if (gone) return;
        setError(message);
        setIsLoading(false);
      });
    };
    const listeners: [string, () => void][] = [
      ['loadedmetadata', handleLoadedMetadata],
      ['progress', handleProgress],
      ['seeking', startWaiting],
      ['waiting', startWaiting],
      // The first one is the seek above landing: there is a frame to show
      ['seeked', handleReady],
      ['playing', handleReady],
      // A stall that ends while paused fires no `playing`
      ['canplay', stopWaiting],
      ['error', handleError],
    ];
    listeners.forEach(([type, listener]) => video.addEventListener(type, listener));
    video.src = url;
    return () => {
      gone = true;
      probe.abort();
      clearTimeout(firstFrameTimer);
      stopWaiting();
      listeners.forEach(([type, listener]) => video.removeEventListener(type, listener));
      video.removeAttribute('src');
      video.load();
    };
  }, [snapshot, videoElement]);

  // Handle video time update - constrain to selection
  // This effect depends on isLoading so it runs once the video is loaded
  useEffect(() => {
    const video = videoElement;
    if (!video || isLoading) return; // Wait until the video is loaded

    logger.dev('Attaching timeupdate listener to video element');

    const handleTimeUpdate = () => {
      const time = video.currentTime;

      // Update current time on every frame for smooth playhead movement
      setCurrentTime(time);

      // A press on the timeline may seek past the selection: only playback loops or stops there
      if (video.paused && !video.ended) return;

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
  }, [isLoading, videoElement]); // Re-attach when loading completes

  // Playback controls with video readiness checks
  // Play needs the metadata only: iOS loads no frame before a tap
  const handlePlaySelection = () => {
    if (!videoRef.current || videoRef.current.readyState < 1) return;
    videoRef.current.currentTime = startTime;
    videoRef.current.play().catch((err) => {
      logger.error('Failed to play:', err);
    });
    setIsPlaying(true);
  };

  const handleTogglePlay = () => {
    if (!videoRef.current || videoRef.current.readyState < 1) return;
    if (isPlaying) {
      videoRef.current.pause();
      setIsPlaying(false);
    } else {
      // At or past the selection's end (a press can seek there) playing would stop at once
      if (videoRef.current.currentTime >= endTime - 0.1) videoRef.current.currentTime = startTime;
      videoRef.current.play().catch((err) => {
        logger.error('Failed to play:', err);
      });
      setIsPlaying(true);
    }
  };

  const handleJumpToStart = () => {
    if (!videoRef.current || videoRef.current.readyState < 1) return;
    videoRef.current.currentTime = startTime;
    setCurrentTime(startTime);
  };

  const handleJumpToEnd = () => {
    if (!videoRef.current || videoRef.current.readyState < 1) return;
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
      if (!videoRef.current || videoRef.current.readyState < 1) return;
      const time = Math.max(0, Math.min(maxDuration, seconds));
      videoRef.current.currentTime = time;
      setCurrentTime(time);
    },
    [maxDuration]
  );

  const pause = useCallback(() => {
    videoRef.current?.pause();
    setIsPlaying(false);
  }, []);

  const resnapshot = useCallback(() => setSnapshotRequest((n) => n + 1), []);

  // Retry loading the preview after an error: a fresh snapshot (the old one
  // may have expired or been tidied away on the server).
  const handleRetry = useCallback(() => {
    keepRangeRef.current = true;
    setError(null);
    setIsLoading(true);
    setSnapshotRequest((n) => n + 1);
  }, []);

  // Refresh segments: a fresh snapshot. This is the ONLY path that updates
  // maxDuration after initialization, so the timeline stays stable while the
  // user is actively trimming.
  const handleRefreshSegments = useCallback(() => {
    keepRangeRef.current = false;
    setSnapshotRequest((n) => n + 1);
  }, []);

  const hasActiveSession = !!sessionInfo?.hasActiveSession;
  // The last snapshot was empty and the buffer still has no time in it
  const nothingRecorded = warmingUp && maxDuration === 0 && !sessionInfo?.totalDurationSeconds;
  const waiting = trimWaiting({
    sessionLoading,
    hasActiveSession,
    nothingRecorded,
    error,
    maxDuration,
    isLoading,
    isBuffering,
  });
  const [isSlow, setIsSlow] = useState(false);
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setIsSlow(true), SLOW_AFTER_MS);
    return () => {
      clearTimeout(timer);
      setIsSlow(false);
    };
  }, [waiting]);

  return {
    videoRef: attachVideo,
    sessionLoading,
    hasActiveSession,
    isLoading,
    isBuffering,
    isSlow,
    nothingRecorded,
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
    pause,
    resnapshot,
  };
}
