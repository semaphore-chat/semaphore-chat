import React, { useState, useCallback, useEffect, useRef, Suspense, lazy } from 'react';
import {
  Dialog,
  DialogTitle,
  DialogContent,
  DialogActions,
  Button,
  Box,
  Typography,
  ButtonGroup,
  CircularProgress,
  RadioGroup,
  FormControlLabel,
  Radio,
  MenuItem,
  Select,
  FormControl,
  InputLabel,
  Collapse,
} from '@mui/material';
import { VideocamOutlined, Download, Send, VideoLibrary, ContentCut } from '@mui/icons-material';
import { useNotification } from '../../contexts/NotificationContext';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import {
  channelsControllerFindAllForCommunityOptions,
  livekitControllerGetSessionInfoOptions,
  directMessagesControllerFindUserDmGroupsOptions,
} from '../../api-client/@tanstack/react-query.gen';
import {
  livekitControllerCaptureReplay,
  livekitControllerCaptureReplayAsync,
} from '../../api-client/sdk.gen';
import type {
  LivekitControllerCaptureReplayData,
  LivekitControllerCaptureReplayAsyncData,
} from '../../api-client/types.gen';
import {
  callReplayApi,
  isAbortError,
  replayErrorMessage,
  replayFileExtension,
  retryOnceIfReplayBusy,
  ReplayHttpError,
} from '../../utils/replayRequest';
import { downloadBlob } from '../../utils/format';
import { invalidateClipQueries } from '../../utils/queryInvalidation';
import { ServerEvents } from '@semaphore-chat/shared';
import { useServerEvent } from '../../socket-hub/useServerEvent';

import { useParams } from 'react-router-dom';
import { getApiUrl } from '../../config/env';
import { getAccessToken } from '../../utils/tokenService';
import type { Channel } from '../../types/channel.type';
import type { DirectMessageGroup } from '../../types/direct-message.type';
import { logger } from '../../utils/logger';
import { useResponsive } from '../../hooks/useResponsive';

// TrimPreview is the sole hls.js importer in the app; lazy-load it so hls.js
// is only fetched when the user opens the custom-trim UI (see PR-11).
const TrimPreview = lazy(() => import('./TrimPreview').then((m) => ({ default: m.TrimPreview })));

interface CaptureReplayModalProps {
  open: boolean;
  onClose: () => void;
}

interface DurationPreset {
  minutes: 1 | 2 | 5 | 10;
  label: string;
  estimatedSizeMB: number;
}

const DURATION_PRESETS: DurationPreset[] = [
  { minutes: 1, label: '1 min', estimatedSizeMB: 45 },
  { minutes: 2, label: '2 min', estimatedSizeMB: 90 },
  { minutes: 5, label: '5 min', estimatedSizeMB: 225 },
  { minutes: 10, label: '10 min', estimatedSizeMB: 450 },
];

export const CaptureReplayModal: React.FC<CaptureReplayModalProps> = ({
  open,
  onClose,
}) => {
  const { isMobile } = useResponsive();

  const [selectedDuration, setSelectedDuration] = useState<1 | 2 | 5 | 10>(5);
  const [destination, setDestination] = useState<'library' | 'channel' | 'dm' | 'download'>('library');
  const [selectedChannelId, setSelectedChannelId] = useState<string>('');
  const [selectedDmGroupId, setSelectedDmGroupId] = useState<string>('');
  const [isDownloading, setIsDownloading] = useState(false);
  const [useCustomTrim, setUseCustomTrim] = useState(false);
  const [customRange, setCustomRange] = useState<{ start: number; end: number }>({ start: 0, end: 60 });
  // Passthrough recording: the preview snapshot the custom range refers to
  const [trimSnapshotId, setTrimSnapshotId] = useState<string | null>(null);

  const queryClient = useQueryClient();
  const { showNotification } = useNotification();
  // A busy server (503) says when to come back: show it, then retry once.
  const onBusy = useCallback((message: string) => showNotification(message, 'info'), [showNotification]);
  // The request in flight (with its busy wait); closing the dialog aborts it,
  // so nothing is saved, posted or downloaded after the user has left.
  const requestRef = useRef<AbortController | null>(null);
  const newRequest = () => {
    requestRef.current?.abort();
    requestRef.current = new AbortController();
    return requestRef.current.signal;
  };
  useEffect(() => {
    if (!open) requestRef.current?.abort();
  }, [open]);
  useEffect(() => () => requestRef.current?.abort(), []);
  const { mutateAsync: captureReplay, isPending: isCaptureLoading } = useMutation({
    mutationFn: ({ body, signal }: Pick<LivekitControllerCaptureReplayData, 'body'> & { signal: AbortSignal }) =>
      callReplayApi(() => livekitControllerCaptureReplay({ body, signal }), onBusy, { signal }),
    onSuccess: () => invalidateClipQueries(queryClient),
  });
  // Passthrough recording: clips are made in the background; the result
  // arrives as replayClipReady / replayClipFailed.
  const { mutateAsync: captureReplayAsync, isPending: isQueueing } = useMutation({
    mutationFn: ({ body, signal }: Pick<LivekitControllerCaptureReplayAsyncData, 'body'> & { signal: AbortSignal }) =>
      callReplayApi(() => livekitControllerCaptureReplayAsync({ body, signal }), onBusy, { signal }),
  });
  const isLoading = isCaptureLoading || isQueueing;
  const { data: sessionInfo } = useQuery({
    ...livekitControllerGetSessionInfoOptions(),
    enabled: open,
  });
  const isPassthrough = sessionInfo?.recording === 'passthrough';
  const pendingClipJobs = useRef(new Set<string>());

  useServerEvent(ServerEvents.REPLAY_CLIP_READY, (payload) => {
    if (!pendingClipJobs.current.delete(payload.jobId)) return;
    invalidateClipQueries(queryClient);
    showNotification('Recording saved', 'success');
  });
  useServerEvent(ServerEvents.REPLAY_CLIP_FAILED, (payload) => {
    if (!pendingClipJobs.current.delete(payload.jobId)) return;
    // It may have been saved to the library without being posted
    invalidateClipQueries(queryClient);
    showNotification(payload.error || 'Failed to capture replay', 'error');
  });

  const handleCustomRangeChange = useCallback((start: number, end: number) => {
    setCustomRange({ start, end });
  }, []);

  // Reset all state when modal opens
  useEffect(() => {
    if (open) {
      setSelectedDuration(5);
      setDestination('library');
      setSelectedChannelId('');
      setSelectedDmGroupId('');
      setUseCustomTrim(false);
      setCustomRange({ start: 0, end: 60 });
      setTrimSnapshotId(null);
    }
  }, [open]);

  // Get current community ID from URL params
  const { communityId } = useParams<{ communityId: string }>();

  // Fetch channels for the current community
  const { data: channelsData } = useQuery({
    ...channelsControllerFindAllForCommunityOptions({ path: { communityId: communityId || '' } }),
    enabled: !!communityId && destination === 'channel',
  });

  // Fetch DM conversations
  const { data: dmsData } = useQuery({
    ...directMessagesControllerFindUserDmGroupsOptions(),
    enabled: destination === 'dm',
  });

  // Filter to text channels only (no VOICE channels)
  const textChannels = channelsData?.filter((ch: Channel) => ch.type !== 'VOICE') || [];

  // Downloads the replay via blob (with authentication). The file type
  // follows the response: MP4 for an H.264 share, WebM for an older one.
  const downloadReplay = async (url: string, signal: AbortSignal) => {
    const token = getAccessToken();
    if (!token) {
      throw new Error('Not authenticated');
    }

    const response = await retryOnceIfReplayBusy(
      () => fetch(getApiUrl(url), { headers: { Authorization: `Bearer ${token}` }, signal }),
      (r) => r,
      onBusy,
      { signal },
    );

    if (!response.ok) {
      throw await ReplayHttpError.from(response);
    }

    const extension = replayFileExtension(response.headers.get('Content-Type'));
    const blob = await response.blob();
    if (signal.aborted) return;
    const blobUrl = URL.createObjectURL(blob);

    try {
      downloadBlob(blobUrl, `replay-${Date.now()}.${extension}`);
    } finally {
      // Always clean up blob URL to prevent memory leaks
      URL.revokeObjectURL(blobUrl);
    }
  };

  const handleCapture = async () => {
    const signal = newRequest();
    try {
      // Validate destination-specific fields
      if (destination === 'channel' && !selectedChannelId) {
        showNotification('Please select a channel', 'error');
        return;
      }
      if (destination === 'dm' && !selectedDmGroupId) {
        showNotification('Please select a DM conversation', 'error');
        return;
      }

      // Handle download-only (streaming with blob download)
      if (destination === 'download') {
        setIsDownloading(true);
        try {
          // A trim downloads the same range it would cut into a clip; the
          // server ignores the preset when a range is sent.
          const query = useCustomTrim
            ? `startSeconds=${customRange.start}&endSeconds=${customRange.end}`
            : `durationMinutes=${selectedDuration}`;
          await downloadReplay(`/livekit/replay/stream?${query}`, signal);
          if (signal.aborted) return;
          showNotification('Replay clip downloaded successfully!', 'success');
          onClose();
        } catch (error) {
          if (isAbortError(error) || signal.aborted) return;
          logger.error('Failed to download replay:', error);
          showNotification(replayErrorMessage(error, 'Failed to download replay clip'), 'error');
        } finally {
          setIsDownloading(false);
        }
        return;
      }

      // Handle library/channel/DM saving
      const captureRequest = useCustomTrim
        ? {
            startSeconds: customRange.start,
            endSeconds: customRange.end,
            destination: destination as 'library' | 'channel' | 'dm',
            ...(destination === 'channel' && { targetChannelId: selectedChannelId }),
            ...(destination === 'dm' && { targetDirectMessageGroupId: selectedDmGroupId }),
          }
        : {
            durationMinutes: selectedDuration,
            destination: destination as 'library' | 'channel' | 'dm',
            ...(destination === 'channel' && { targetChannelId: selectedChannelId }),
            ...(destination === 'dm' && { targetDirectMessageGroupId: selectedDmGroupId }),
          };

      if (isPassthrough) {
        const { jobId } = await captureReplayAsync({
          body: {
            ...captureRequest,
            ...(useCustomTrim && trimSnapshotId && { snapshotId: trimSnapshotId }),
          },
          signal,
        });
        pendingClipJobs.current.add(jobId);
        showNotification("Making your clip. We'll let you know when it's saved.", 'info');
        onClose();
        return;
      }

      await captureReplay({ body: captureRequest, signal });

      showNotification('Recording saved', 'success');

      onClose();
    } catch (error: unknown) {
      if (isAbortError(error) || signal.aborted) return;
      logger.error('Failed to capture replay:', error);
      showNotification(replayErrorMessage(error, 'Failed to capture replay'), 'error');
    }
  };

  const selectedPreset = DURATION_PRESETS.find(p => p.minutes === selectedDuration);

  return (
    <Dialog
      open={open}
      onClose={onClose}
      maxWidth={useCustomTrim ? false : 'sm'}
      fullWidth={!useCustomTrim}
      fullScreen={isMobile && useCustomTrim}
      PaperProps={{
        sx: {
          backgroundColor: 'background.paper',
          ...(useCustomTrim && !isMobile && {
            width: '90vw',
            maxWidth: '90vw',
            height: '90vh',
            maxHeight: '90vh',
            transition: 'all 0.3s ease-in-out',
          }),
        },
      }}
    >
      <DialogTitle>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          <VideocamOutlined />
          <Typography variant="h6">Capture Replay</Typography>
        </Box>
      </DialogTitle>

      <DialogContent>
        <Box sx={{ py: 2 }}>
          {/* Duration Selection */}
          <Typography variant="body2" color="text.secondary" gutterBottom>
            How much time would you like to capture?
          </Typography>

          <Box sx={{ mt: 2, mb: 3 }}>
            <ButtonGroup
              variant="outlined"
              fullWidth
              sx={{
                display: 'grid',
                gridTemplateColumns: isMobile ? 'repeat(2, 1fr)' : 'repeat(4, 1fr)',
                gap: 1,
                mb: 2,
              }}
            >
              {DURATION_PRESETS.map((preset) => (
                <Button
                  key={preset.minutes}
                  variant={!useCustomTrim && selectedDuration === preset.minutes ? 'contained' : 'outlined'}
                  onClick={() => {
                    setSelectedDuration(preset.minutes);
                    setUseCustomTrim(false);
                  }}
                  sx={{
                    flexDirection: 'column',
                    py: isMobile ? 1.5 : 2,
                    gridColumn: 'span 1',
                  }}
                >
                  <Typography variant={isMobile ? 'body1' : 'h6'}>{preset.label}</Typography>
                  <Typography variant="caption" sx={{ mt: 0.5 }}>
                    ~{preset.estimatedSizeMB}MB
                  </Typography>
                </Button>
              ))}
            </ButtonGroup>

            <Button
              variant={useCustomTrim ? 'contained' : 'outlined'}
              onClick={() => setUseCustomTrim(!useCustomTrim)}
              startIcon={<ContentCut />}
              fullWidth
            >
              {useCustomTrim ? 'Custom Trim (Active)' : 'Custom Trim'}
            </Button>

            <Collapse in={useCustomTrim} unmountOnExit>
              <Suspense fallback={<CircularProgress size={24} />}>
                <TrimPreview onRangeChange={handleCustomRangeChange} onSnapshotChange={setTrimSnapshotId} />
              </Suspense>
            </Collapse>
          </Box>

          {/* Destination Selection */}
          <Typography variant="body2" color="text.secondary" gutterBottom sx={{ mt: 3 }}>
            What would you like to do with the clip?
          </Typography>

          <RadioGroup
            value={destination}
            onChange={(e) => setDestination(e.target.value as 'library' | 'channel' | 'dm' | 'download')}
            sx={{ mt: 1 }}
          >
            <FormControlLabel
              value="library"
              control={<Radio />}
              sx={{ alignItems: 'flex-start', mb: 1 }}
              label={
                <Box sx={{ display: 'flex', alignItems: 'flex-start', gap: 1, pt: 0.5 }}>
                  <VideoLibrary fontSize="small" sx={{ mt: 0.25 }} />
                  <Box>
                    <Typography variant="body2">Save to my library</Typography>
                    <Typography variant="caption" color="text.secondary">
                      Access later from your profile settings
                    </Typography>
                  </Box>
                </Box>
              }
            />
            <FormControlLabel
              value="channel"
              control={<Radio />}
              sx={{ alignItems: 'flex-start', mb: 1 }}
              label={
                <Box sx={{ display: 'flex', alignItems: 'flex-start', gap: 1, pt: 0.5 }}>
                  <Send fontSize="small" sx={{ mt: 0.25 }} />
                  <Box>
                    <Typography variant="body2">Share to channel</Typography>
                    <Typography variant="caption" color="text.secondary">
                      Post in a channel and save to your library
                    </Typography>
                  </Box>
                </Box>
              }
            />
            <FormControlLabel
              value="dm"
              control={<Radio />}
              sx={{ alignItems: 'flex-start', mb: 1 }}
              label={
                <Box sx={{ display: 'flex', alignItems: 'flex-start', gap: 1, pt: 0.5 }}>
                  <Send fontSize="small" sx={{ mt: 0.25 }} />
                  <Box>
                    <Typography variant="body2">Share to DM</Typography>
                    <Typography variant="caption" color="text.secondary">
                      Send to a conversation and save to your library
                    </Typography>
                  </Box>
                </Box>
              }
            />
            <FormControlLabel
              value="download"
              control={<Radio />}
              sx={{ alignItems: 'flex-start', mb: 1 }}
              label={
                <Box sx={{ display: 'flex', alignItems: 'flex-start', gap: 1, pt: 0.5 }}>
                  <Download fontSize="small" sx={{ mt: 0.25 }} />
                  <Box>
                    <Typography variant="body2">Download only</Typography>
                    <Typography variant="caption" color="text.secondary">
                      Download to your device without saving to server
                    </Typography>
                  </Box>
                </Box>
              }
            />
          </RadioGroup>

          {/* Channel Selector */}
          {destination === 'channel' && (
            <FormControl fullWidth sx={{ mt: 2 }}>
              <InputLabel>Select Channel</InputLabel>
              <Select
                value={selectedChannelId}
                onChange={(e) => setSelectedChannelId(e.target.value)}
                label="Select Channel"
              >
                {textChannels.map((channel: Channel) => (
                  <MenuItem key={channel.id} value={channel.id}>
                    #{channel.name}
                  </MenuItem>
                ))}
              </Select>
            </FormControl>
          )}

          {/* DM Selector */}
          {destination === 'dm' && (
            <FormControl fullWidth sx={{ mt: 2 }}>
              <InputLabel>Select DM</InputLabel>
              <Select
                value={selectedDmGroupId}
                onChange={(e) => setSelectedDmGroupId(e.target.value)}
                label="Select DM"
              >
                {dmsData?.map((dm: DirectMessageGroup) => (
                  <MenuItem key={dm.id} value={dm.id}>
                    {dm.members.map((member) => member.user.username).join(', ')}
                  </MenuItem>
                ))}
              </Select>
            </FormControl>
          )}

          {/* Info Box */}
          {!useCustomTrim && (
            <Box
              sx={{
                mt: 3,
                p: 2,
                backgroundColor: 'action.hover',
                borderRadius: 1,
              }}
            >
              <Typography variant="body2" color="text.secondary">
                <strong>Note:</strong> The replay will be captured from your current screen share buffer.
                Make sure you've been sharing your screen for at least {selectedPreset?.label} to
                capture the full duration.
              </Typography>
            </Box>
          )}
        </Box>
      </DialogContent>

      <DialogActions sx={{ px: 3, pb: 2 }}>
        <Button onClick={onClose} disabled={isLoading || isDownloading}>
          Cancel
        </Button>
        <Button
          variant="contained"
          onClick={handleCapture}
          disabled={isLoading || isDownloading}
          startIcon={(isLoading || isDownloading) ? <CircularProgress size={20} /> : <VideocamOutlined />}
        >
          {isDownloading
            ? 'Downloading...'
            : isLoading
              ? 'Capturing...'
              : 'Capture'}
        </Button>
      </DialogActions>
    </Dialog>
  );
};
