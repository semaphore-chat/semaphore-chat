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
import { useResponsive } from '../../hooks/useResponsive';
import { useReplayTrim, type UseReplayTrimOptions } from '../../data/replayTrim';
import TrimTimeline from './TrimTimeline';

export const TrimPreview: React.FC<UseReplayTrimOptions> = ({ onRangeChange, onSnapshotChange }) => {
  const { isMobile } = useResponsive();
  const {
    videoRef,
    sessionLoading,
    hasActiveSession,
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
    playSelection,
    togglePlay,
    jumpToStart,
    jumpToEnd,
    retry,
    refresh,
    resnapshot,
  } = useReplayTrim({ onRangeChange, onSnapshotChange });

  const timelineRef = useRef<HTMLDivElement>(null);
  const [isDragging, setIsDragging] = useState<'start' | 'end' | null>(null);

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

      if (isDragging === 'start') setStart(newTime);
      else setEnd(newTime);
    },
    [isDragging, maxDuration, setStart, setEnd]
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

  // Click on timeline to seek (anywhere on the timeline, not just within selection)
  const handleTimelineClick = (e: React.MouseEvent) => {
    if (!timelineRef.current || isDragging) return;

    const rect = timelineRef.current.getBoundingClientRect();
    const x = e.clientX - rect.left;
    if (x < 0 || x > rect.width) return;

    seek((x / rect.width) * maxDuration);
  };

  if (sessionLoading) {
    return (
      <Box display="flex" justifyContent="center" py={4}>
        <CircularProgress size={32} />
      </Box>
    );
  }

  if (!hasActiveSession) {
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
            <Button color="inherit" size="small" onClick={resnapshot}>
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
              <Button color="inherit" size="small" onClick={retry}>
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
          <IconButton onClick={jumpToStart} size="small" aria-label="Jump to start of selection">
            <SkipPrevious />
          </IconButton>
        </Tooltip>
        <Tooltip title={isPlaying ? 'Pause' : 'Play'}>
          <IconButton onClick={togglePlay} size="small" aria-label={isPlaying ? 'Pause playback' : 'Play video'}>
            {isPlaying ? <Pause /> : <PlayArrow />}
          </IconButton>
        </Tooltip>
        <Tooltip title="Play selection from start">
          <IconButton onClick={playSelection} color="primary" aria-label="Play selection from start">
            <Replay />
          </IconButton>
        </Tooltip>
        <Tooltip title="Jump to end">
          <IconButton onClick={jumpToEnd} size="small" aria-label="Jump to end of selection">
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
          <IconButton onClick={refresh} size="small" aria-label="Refresh segments">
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
