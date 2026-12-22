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
import { useAppUpdate } from '../../data/appUpdate';
import { useNativeAppDownload, useNativeAppNudge } from '../../data/nativeAppNudge';

const NativeAppCard = lazy(() => import('./NativeAppCard'));

/** MUI's snackbar layer, which the other floating notices are on. */
const TOAST_LAYER = 1400;
/** The card's widest on a phone or tablet. */
const MAX_WIDTH = 400;

/**
 * The classic shell's floating offer. One snackbar at a time (BottomChromeContext); it also waits while another banner
 * is on screen (the "new design" strip, a web or desktop app update). With `givesWayToNewDesign` it also stays away
 * while the account has the new design on, because this shell is about to be replaced: true in a browser only, as
 * the desktop app keeps this shell (shell/chooseShell.ts).
 *
 * `covered` keeps the offer in place but unseen, under a dialog it opened, so focus can return to its button.
 */
export const ClassicOffer: React.FC<{
  wanted: boolean;
  testId: string;
  givesWayToNewDesign?: boolean;
  covered?: boolean;
  children: React.ReactNode;
}> = ({ wanted: offered, testId, givesWayToNewDesign = false, covered = false, children }) => {
  const newDesignStrip = useHasChromeItem('new-design-strip');
  const design = useNewDesignSwitch();
  const webUpdate = useWebUpdate();
  const appUpdate = useAppUpdate().state !== 'none';
  // The strip waits for the account's settings, so wait with it rather than show first and be covered.
  const settling = design !== null && !design.serverSettingsApplied;
  const switching = givesWayToNewDesign && design?.newDesign === true;
  const wanted = offered && !newDesignStrip && !settling && !switching && webUpdate === null && !appUpdate;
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
      data-testid={testId}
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
        // Not `visibility`: that would stop the button taking focus back as the dialog closes.
        opacity: covered ? 0 : undefined,
        pointerEvents: covered ? 'none' : undefined,
      }}
    >
      <Suspense fallback={null}>{children}</Suspense>
    </div>
  );
};

const NativeAppSnackbar: React.FC = () => {
  const nudge = useNativeAppNudge();
  return (
    <ClassicOffer wanted={nudge !== null} testId="native-app-offer" givesWayToNewDesign>
      {nudge && <NativeAppCard download={nudge.download} onDismiss={nudge.dismiss} />}
    </ClassicOffer>
  );
};

/** Nothing (and no call, socket or chrome hooks) where there is no native app to offer. */
export const NativeAppNudge: React.FC = () => (useNativeAppDownload() ? <NativeAppSnackbar /> : null);
