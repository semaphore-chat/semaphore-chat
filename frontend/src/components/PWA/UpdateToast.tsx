import React, { useState } from 'react';
import { useSyncExternalStore } from 'react';
import { Snackbar, Button } from '@mui/material';
import {
  subscribeSwUpdate,
  shouldShowUpdate,
  applyUpdate,
  isUpdateHeld,
  UPDATE_HELD_TEXT,
} from '../../utils/swUpdate';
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
 * "Update available" toast.
 *
 * With registerType: "prompt", a new service worker installs but waits instead
 * of auto-activating. This toast lets the user apply the update on their terms
 * (calling applyUpdate → updateSW(true) → SKIP_WAITING + reload).
 *
 * It stays hidden while the update is deferred — the voice layer raises the
 * deferral flag during a call (see swUpdate.setUpdateDeferred) so an update
 * never reloads the page mid-call. Once the call ends the toast reappears.
 *
 * It queues with the other snackbars (only one shows at a time; the update
 * goes ahead of the install prompt) and sits above the nav / voice bar /
 * composer via BottomChromeContext.
 *
 * Shows nothing (and holds no place in the queue) while the new design's shell is shown: its banner
 * row offers the update.
 */
export const UpdateToast: React.FC = () => {
  const classic = useShownShellKind() === 'classic';
  const waiting = useSyncExternalStore(subscribeSwUpdate, shouldShowUpdate);
  const show = waiting && classic;
  const held = useSyncExternalStore(subscribeSwUpdate, isUpdateHeld);
  const [isReloading, setIsReloading] = useState(false);
  const isMyTurn = useToastQueue('update', TOAST_PRIORITY.UPDATE, show);
  const open = show && isMyTurn;
  const placement = useToastPlacement();
  const offset = useBottomChromeOffset(BOTTOM_CHROME_ORDER.TOAST, { skipOrders: placement.skipOrders });
  const snackbarGap = useSnackbarGap();
  const measureRef = useMeasuredChromeItem({
    extraHeight: snackbarGap,
    id: 'toast-update',
    order: BOTTOM_CHROME_ORDER.TOAST,
    fallbackHeight: 48,
    enabled: open,
  });

  const handleReload = () => {
    setIsReloading(true);
    // applyUpdate triggers a reload once the new SW activates; held back or
    // rejected, the button is re-enabled so the user can retry.
    void applyUpdate().then(
      (result) => result === 'held' && setIsReloading(false),
      () => setIsReloading(false),
    );
  };

  return (
    <Snackbar
      ref={measureRef}
      open={open}
      anchorOrigin={placement.anchorOrigin}
      data-chrome-offset={offset.px}
      sx={{ ...snackbarBottomSx(offset, snackbarGap), maxWidth: placement.maxWidth }}
      message={held ? UPDATE_HELD_TEXT : 'Update available'}
      action={
        <Button
          color="primary"
          size="small"
          onClick={handleReload}
          disabled={isReloading}
        >
          Reload
        </Button>
      }
    />
  );
};

export default UpdateToast;
