import React, { startTransition, useState } from 'react';
import { Box, Button, Snackbar, Typography } from '@mui/material';
import { useLocation, useNavigate } from 'react-router-dom';
import { useElectronAPI } from '../../contexts/ElectronContext';
import { useNewDesignSwitch } from '../../contexts/ThemeContext';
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
import { parseDesignParam, useDesignPreview } from '../../shell/designPreview';
import { chooseShell } from '../../shell/chooseShell';
import { INBOX_PATH } from '../../shell/loungeRoutes';
import { useShellWidthRange } from '../../shell/widthRange';
import { dismissNewDesignBanner, readNewDesignBannerDismissed } from '../../shell/newDesignBanner';

/**
 * "Try the new design?" offer in the classic shell. A snackbar like the install prompt: it queues behind
 * the update and install toasts (one at a time) and sits above the nav, voice bar and composer, so it
 * never pushes the layout. Web only (the desktop app does not show real screens in the new shell yet),
 * and only until "Try it" or "No thanks" is chosen. "Try it" turns the account setting on, which
 * switches the shell at once; "No thanks" is remembered in this browser.
 */
export const NewDesignBanner: React.FC = () => {
  const design = useNewDesignSwitch();
  const isElectron = useElectronAPI() !== null;
  const { pathname, search } = useLocation();
  const preview = useDesignPreview();
  const hasParam = parseDesignParam(search) !== null;
  const navigate = useNavigate();
  const width = useShellWidthRange();
  const [dismissed, setDismissed] = useState(readNewDesignBannerDismissed);
  // Only once the account's settings are in (the cached value may be stale), and not while a ?design= preview rules this tab.
  const wanted =
    design !== null && design.serverSettingsApplied && !design.newDesign && !isElectron && !dismissed && preview === null && !hasParam;
  const isMyTurn = useToastQueue('new-design', TOAST_PRIORITY.NEW_DESIGN, wanted);
  const placement = useToastPlacement();
  const offset = useBottomChromeOffset(BOTTOM_CHROME_ORDER.TOAST, { skipOrders: placement.skipOrders });
  const gap = useSnackbarGap();
  const measureRef = useMeasuredChromeItem({
    extraHeight: gap,
    id: 'toast-new-design',
    order: BOTTOM_CHROME_ORDER.TOAST,
    fallbackHeight: 88,
    enabled: wanted && isMyTurn,
  });

  if (!wanted || !isMyTurn) return null;

  return (
    <Snackbar
      ref={measureRef}
      open
      anchorOrigin={placement.anchorOrigin}
      data-chrome-offset={offset.px}
      sx={{ ...snackbarBottomSx(offset, gap), maxWidth: placement.maxWidth }}
    >
      <Box
        role="status"
        aria-live="polite"
        sx={{
          display: 'flex',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: 1,
          width: '100%',
          boxSizing: 'border-box',
          bgcolor: 'background.paper',
          borderRadius: 2,
          px: 2,
          py: 1.5,
          boxShadow: 8,
          border: '1px solid',
          borderColor: 'divider',
        }}
      >
        <Box sx={{ flex: '1 1 200px', minWidth: 0 }}>
          <Typography variant="body2" fontWeight={600}>
            Try the new design?
          </Typography>
          <Typography variant="caption" color="text.secondary" sx={{ display: 'block' }}>
            A cleaner, denser look. You can switch back any time in Settings &gt; Appearance.
          </Typography>
        </Box>
        <Box sx={{ display: 'flex', gap: 1, ml: 'auto' }}>
          <Button
            size="small"
            onClick={() => {
              dismissNewDesignBanner();
              setDismissed(true);
            }}
          >
            No thanks
          </Button>
          <Button size="small" variant="contained" onClick={() => {
              // Any choice is remembered: the offer never returns here, even after switching back.
              dismissNewDesignBanner();
              design.setNewDesign(true);
              // A page the new shell does not show yet (Home) would stay as it is: land on the inbox instead,
              // so "Try it" visibly does what it says.
              if (chooseShell({ pathname, enabled: true, width, electron: false }).kind === 'classic') {
                startTransition(() => {
                  void navigate(INBOX_PATH);
                });
              }
            }}>
            Try it
          </Button>
        </Box>
      </Box>
    </Snackbar>
  );
};
