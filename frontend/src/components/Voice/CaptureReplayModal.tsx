import React, { Suspense, lazy } from 'react';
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
import { useParams } from 'react-router-dom';
import type { Channel } from '../../types/channel.type';
import type { DirectMessageGroup } from '../../types/direct-message.type';
import { useResponsive } from '../../hooks/useResponsive';
import { DURATION_PRESETS, useReplayCapture } from '../../data/replayCapture';
import { useReplayClipJobs } from '../../data/replayClipJobs';

// Lazy-load TrimPreview so the trim UI (and its video player) is only fetched
// when the user opens the custom-trim UI.
const TrimPreview = lazy(() => import('./TrimPreview').then((m) => ({ default: m.TrimPreview })));

interface CaptureReplayModalProps {
  open: boolean;
  onClose: () => void;
}

export const CaptureReplayModal: React.FC<CaptureReplayModalProps> = ({
  open,
  onClose,
}) => {
  const { isMobile } = useResponsive();

  // Get current community ID from URL params
  const { communityId } = useParams<{ communityId: string }>();
  const {
    duration: selectedDuration,
    setDuration: setSelectedDuration,
    destination,
    setDestination,
    channelId: selectedChannelId,
    setChannelId: setSelectedChannelId,
    dmGroupId: selectedDmGroupId,
    setDmGroupId: setSelectedDmGroupId,
    customTrim: useCustomTrim,
    setCustomTrim: setUseCustomTrim,
    setRange: handleCustomRangeChange,
    setSnapshotId: setTrimSnapshotId,
    textChannels,
    dms: dmsData,
    isCapturing: isLoading,
    isDownloading,
    capture: handleCapture,
  } = useReplayCapture({ open, communityId, onClose });
  // Clips are made in the background; the result arrives as replayClipReady
  // / replayClipFailed.
  useReplayClipJobs();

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
                {dmsData.map((dm: DirectMessageGroup) => (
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
