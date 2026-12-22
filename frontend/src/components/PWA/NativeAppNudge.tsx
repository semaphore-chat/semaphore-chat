import React, { lazy, Suspense } from 'react';
import {
  BOTTOM_CHROME_ORDER,
  TOAST_PRIORITY,
  useBottomChromeOffset,
  useHasChromeItem,
  useMeasuredChromeItem,
  useSnackbarGap,
  useToastPlacement,
  useToastQueue,
} from '../../contexts/BottomChromeContext';
import { useNewDesignSwitch } from '../../contexts/ThemeContext';
import { useWebUpdate } from '../../data/pwa';
import { useNativeAppDownload, useNativeAppNudge } from '../../data/nativeAppNudge';

const NativeAppCard = lazy(() => import('./NativeAppCard'));

/** MUI's snackbar layer, which the other floating notices are on. */
const TOAST_LAYER = 1400;
/** The card's widest on a phone or tablet. */
const MAX_WIDTH = 400;

/**
 * The classic shell's offer of the native app (the new shell has it in its banner row). One snackbar at a time
 * (BottomChromeContext); it also waits while another banner is on screen (the "new design" strip, a web update), and
 * while the account has the new design on: this shell is about to be replaced.
 */
const NativeAppSnackbar: React.FC = () => {
  const nudge = useNativeAppNudge();
  const newDesignStrip = useHasChromeItem('new-design-strip');
  const design = useNewDesignSwitch();
  const webUpdate = useWebUpdate();
  // The strip waits for the account's settings, so wait with it rather than show first and be covered.
  const settling = design !== null && !design.serverSettingsApplied;
  const switching = design?.newDesign === true;
  const wanted = nudge !== null && !newDesignStrip && !settling && !switching && webUpdate === null;
  const isMyTurn = useToastQueue('native-app', TOAST_PRIORITY.INSTALL, wanted);
  const open = wanted && isMyTurn;
  const placement = useToastPlacement();
  const offset = useBottomChromeOffset(BOTTOM_CHROME_ORDER.TOAST, { skipOrders: placement.skipOrders });
  const snackbarGap = useSnackbarGap();
  const measureRef = useMeasuredChromeItem({
    extraHeight: snackbarGap,
    id: 'toast-native-app',
    order: BOTTOM_CHROME_ORDER.TOAST,
    fallbackHeight: 120,
    enabled: open,
  });

  if (!open) return null;

  const desktop = placement.anchorOrigin.horizontal === 'left';
  return (
    <div
      ref={measureRef}
      data-testid="native-app-offer"
      data-chrome-offset={offset.px}
      style={{
        position: 'fixed',
        zIndex: TOAST_LAYER,
        bottom: `calc(${offset.css} + ${snackbarGap}px)`,
        left: desktop ? snackbarGap : 0,
        right: desktop ? undefined : 0,
        margin: desktop ? 0 : '0 auto',
        width: `calc(100% - ${snackbarGap * 2}px)`,
        maxWidth: placement.maxWidth ?? MAX_WIDTH,
      }}
    >
      <Suspense fallback={null}>
        <NativeAppCard download={nudge.download} onDismiss={nudge.dismiss} />
      </Suspense>
    </div>
  );
};

/** Nothing (and no call, socket or chrome hooks) where there is no native app to offer. */
export const NativeAppNudge: React.FC = () => (useNativeAppDownload() ? <NativeAppSnackbar /> : null);
