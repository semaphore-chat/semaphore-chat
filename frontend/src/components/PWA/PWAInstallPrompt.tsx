import React, { useState } from 'react';
import {
  Snackbar,
  Button,
  IconButton,
  Box,
  Typography,
  CircularProgress,
  Tooltip,
} from '@mui/material';
import {
  Close as CloseIcon,
  GetApp as InstallIcon,
  PhoneIphone as IPhoneIcon,
} from '@mui/icons-material';
import { useInstallPrompt } from '../../hooks/useInstallPrompt';
import {
  BOTTOM_CHROME_ORDER,
  TOAST_PRIORITY,
  snackbarBottomSx,
  useBottomChromeOffset,
  useMeasuredChromeItem,
  useSnackbarGap,
  useToastPlacement,
  useToastQueue,
} from '../../contexts/BottomChromeContext';
import { useShownShellKind } from '../../shell/shownShellKind';

/**
 * PWA Install Prompt Component
 *
 * Shows a non-intrusive prompt to install the app:
 * - On supported browsers: Shows install button that triggers native prompt
 * - On iOS: Shows instructions for "Add to Home Screen"
 * - Dismissed for 7 days if user closes it
 * - Hidden if app is already installed
 * - Queues behind the "Update available" toast (one snackbar at a time) and
 *   sits above the nav / voice bar / composer (BottomChromeContext)
 * - Shows nothing (and holds no place in the queue) while the new design's shell is
 *   shown: its banner row makes the offer
 */
export const PWAInstallPrompt: React.FC = () => {
  const { isInstallable: installableAnywhere, isIOS, install, dismiss } = useInstallPrompt();
  const classic = useShownShellKind() === 'classic';
  const isInstallable = installableAnywhere && classic;
  const [showIOSInstructions, setShowIOSInstructions] = useState(false);
  const [isInstalling, setIsInstalling] = useState(false);
  const isMyTurn = useToastQueue('install', TOAST_PRIORITY.INSTALL, isInstallable);
  const placement = useToastPlacement();
  const offset = useBottomChromeOffset(BOTTOM_CHROME_ORDER.TOAST, { skipOrders: placement.skipOrders });
  const snackbarGap = useSnackbarGap();
  const measureRef = useMeasuredChromeItem({
    extraHeight: snackbarGap,
    id: 'toast-install',
    order: BOTTOM_CHROME_ORDER.TOAST,
    fallbackHeight: 72,
    enabled: isInstallable && isMyTurn,
  });

  const handleInstall = async () => {
    if (isIOS) {
      setShowIOSInstructions(true);
    } else {
      setIsInstalling(true);
      try {
        const installed = await install();
        if (installed) {
          dismiss();
        }
      } finally {
        setIsInstalling(false);
      }
    }
  };

  if (!isInstallable || !isMyTurn) {
    return null;
  }

  return (
    <>
      <Snackbar
        ref={showIOSInstructions ? undefined : measureRef}
        open={!showIOSInstructions}
        anchorOrigin={placement.anchorOrigin}
        data-chrome-offset={offset.px}
        sx={{ ...snackbarBottomSx(offset, snackbarGap), maxWidth: placement.maxWidth }}
      >
        <Box
          sx={{
            display: 'flex',
            alignItems: 'center',
            gap: 2,
            // In the narrow sidebar-column slot the buttons wrap below the text.
            flexWrap: placement.constrained ? 'wrap' : 'nowrap',
            width: '100%',
            boxSizing: 'border-box',
            bgcolor: 'background.paper',
            borderRadius: 2,
            p: 2,
            boxShadow: 8,
            border: '1px solid',
            borderColor: 'divider',
          }}
        >
          <InstallIcon color="primary" />
          <Box sx={{ flex: placement.constrained ? '1 1 180px' : 1, minWidth: 0 }}>
            <Typography variant="body2" fontWeight={600}>
              Install Semaphore Chat
            </Typography>
            <Typography variant="caption" color="text.secondary">
              Add to your home screen for the best experience
            </Typography>
          </Box>
          <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, ml: placement.constrained ? 'auto' : 0 }}>
          <Button
            variant="contained"
            size="small"
            onClick={handleInstall}
            disabled={isInstalling}
            startIcon={isInstalling ? <CircularProgress size={16} color="inherit" /> : (isIOS ? <IPhoneIcon /> : <InstallIcon />)}
          >
            {isInstalling ? 'Installing...' : 'Install'}
          </Button>
          <Tooltip title="Dismiss">
            <IconButton size="small" onClick={dismiss} aria-label="dismiss">
              <CloseIcon fontSize="small" />
            </IconButton>
          </Tooltip>
          </Box>
        </Box>
      </Snackbar>

      {/* iOS Instructions Dialog */}
      <Snackbar
        ref={showIOSInstructions ? measureRef : undefined}
        open={showIOSInstructions}
        anchorOrigin={placement.anchorOrigin}
        data-chrome-offset={offset.px}
        sx={{ ...snackbarBottomSx(offset, snackbarGap), maxWidth: placement.maxWidth }}
      >
        <Box
          sx={{
            bgcolor: 'background.paper',
            borderRadius: 2,
            p: 3,
            boxShadow: 8,
            border: '1px solid',
            borderColor: 'divider',
            maxWidth: 320,
          }}
        >
          <Box sx={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', mb: 2 }}>
            <Typography variant="subtitle1" fontWeight={600}>
              Install on iOS
            </Typography>
            <Tooltip title="Close">
              <IconButton
                size="small"
                aria-label="Close"
                onClick={() => {
                  setShowIOSInstructions(false);
                  dismiss();
                }}
              >
                <CloseIcon fontSize="small" />
              </IconButton>
            </Tooltip>
          </Box>
          <Typography variant="body2" paragraph>
            1. Tap the <strong>Share</strong> button in Safari
          </Typography>
          <Typography variant="body2" paragraph>
            2. Scroll down and tap <strong>"Add to Home Screen"</strong>
          </Typography>
          <Typography variant="body2">
            3. Tap <strong>"Add"</strong> to install
          </Typography>
        </Box>
      </Snackbar>
    </>
  );
};
