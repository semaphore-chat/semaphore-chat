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
  useToastQueue,
} from '../../contexts/BottomChromeContext';
import { parseDesignParam, useDesignPreview } from '../../shell/designPreview';
import { chooseShell } from '../../shell/chooseShell';
import { INBOX_PATH } from '../../shell/loungeRoutes';
import { useShellWidthRange } from '../../shell/widthRange';
import { dismissNewDesignBanner, readNewDesignBannerDismissed } from '../../shell/newDesignBanner';
import { useFloatDockRegion } from '../../hooks/useFloatDockRegion';
import type { Rect } from '../../utils/pipPosition';

const NewDesignBannerCard = lazy(() => import('./NewDesignBannerCard'));

/** Inset of the card from the chat column's right edge, from `sm` up. */
const WIDE_INSET = 24;
const WIDE_MAX_WIDTH = 360;
/** MUI's appBar (1100) + 1, like the offline banner: above the page chrome, below menus, popovers and dialogs (modal, 1300). */
const BANNER_Z_INDEX = 1101;

/**
 * "Try the new design?" offer in the classic shell. A toast like the install prompt (no MUI): it queues behind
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
  // Tablet and desktop: the chat column above the composer (the message column MessageContainer registers for the
  // voice float card), so the card never covers the channel sidebar, the user card, the members list or a docked panel.
  const chatRegion = useFloatDockRegion();
  // Pages with no chat column (home, settings, a voice room): bottom-right of the page, above the bottom chrome.
  const offset = useBottomChromeOffset(BOTTOM_CHROME_ORDER.TOAST);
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
  const position = bannerPosition({ narrow, region: chatRegion, bottomChrome: offset.css, gap });

  return (
    <div
      ref={measureRef}
      role="status"
      aria-live="polite"
      data-chrome-offset={offset.px}
      data-anchor={narrow ? 'phone' : chatRegion ? 'chat-column' : 'page'}
      style={{
        position: 'fixed',
        zIndex: BANNER_Z_INDEX,
        boxSizing: 'border-box',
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

/**
 * Where the card goes. Phone: full width less 8px, above the nav and composer (bottom chrome). Tablet and desktop:
 * the bottom-right corner of the chat column, just above the composer; with no chat column on the page, the
 * bottom-right of the page above the bottom chrome (the page's own area: the rail and sidebars are on the left).
 */
function bannerPosition({
  narrow,
  region,
  bottomChrome,
  gap,
}: {
  narrow: boolean;
  region: Rect | null;
  bottomChrome: string;
  gap: number;
}): React.CSSProperties {
  if (narrow) return { left: 8, right: 8, bottom: `calc(${bottomChrome} + ${gap}px)` };
  if (!region) return { right: WIDE_INSET, bottom: `calc(${bottomChrome} + ${gap}px)`, maxWidth: WIDE_MAX_WIDTH };
  // The region is in viewport coordinates; a fixed box's right/bottom count from the viewport's edges.
  const viewport = document.documentElement;
  return {
    right: Math.max(0, viewport.clientWidth - (region.left + region.width)) + WIDE_INSET,
    bottom: Math.max(0, viewport.clientHeight - (region.top + region.height)) + gap,
    maxWidth: Math.max(0, Math.min(WIDE_MAX_WIDTH, region.width - 2 * WIDE_INSET)),
  };
}
