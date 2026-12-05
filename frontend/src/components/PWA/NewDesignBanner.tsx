import React, { lazy, startTransition, Suspense, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { useElectronAPI } from '../../contexts/ElectronContext';
import { useNewDesignSwitch } from '../../contexts/ThemeContext';
import {
  BOTTOM_CHROME_ORDER,
  SNACKBAR_GAP,
  TOAST_PRIORITY,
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

const NewDesignBannerCard = lazy(() => import('./NewDesignBannerCard'));

/** MUI's left inset for a bottom-left snackbar from `sm` up (the desktop layout's toast column). */
const DESKTOP_INSET = 24;

/**
 * "Try the new design?" offer in the classic shell. A toast like the install prompt (same place, no MUI): it queues behind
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

  const narrow = gap === SNACKBAR_GAP.xs;
  const centred = placement.anchorOrigin.horizontal === 'center';
  const bottom = `calc(${offset.css} + ${gap}px)`;
  // The place MUI's bottom Snackbar had: full width less 8px on a phone, then centred or at the left corner.
  const position: React.CSSProperties = narrow
    ? { left: 8, right: 8 }
    : centred
      ? { left: '50%', transform: 'translateX(-50%)' }
      : { left: DESKTOP_INSET };

  return (
    <div
      ref={measureRef}
      role="status"
      aria-live="polite"
      data-chrome-offset={offset.px}
      style={{
        position: 'fixed',
        bottom,
        zIndex: 1400,
        boxSizing: 'border-box',
        maxWidth: narrow ? undefined : placement.maxWidth,
        ...position,
        // The kit's card has no shadow of its own: a floating notice needs one.
        filter: 'drop-shadow(0 8px 16px rgba(0, 0, 0, 0.35))',
      }}
    >
      <Suspense fallback={null}>
        <NewDesignBannerCard
          onNoThanks={() => {
            dismissNewDesignBanner();
            setDismissed(true);
          }}
          onTry={() => {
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
          }}
        />
      </Suspense>
    </div>
  );
};
