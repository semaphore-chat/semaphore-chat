import React, { lazy, startTransition, Suspense, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { useElectronAPI } from '../../contexts/ElectronContext';
import { useNewDesignSwitch } from '../../contexts/ThemeContext';
import { TOP_CHROME_ORDER, useChromeItem, useTopChromeOffset } from '../../contexts/BottomChromeContext';
import { parseDesignParam, useDesignPreview } from '../../shell/designPreview';
import { chooseShell } from '../../shell/chooseShell';
import { INBOX_PATH } from '../../shell/loungeRoutes';
import { useShellWidthRange } from '../../shell/widthRange';
import { dismissNewDesignBanner, readNewDesignBannerDismissed } from '../../shell/newDesignBanner';

/** One line of text and a small button: the strip's fixed height, which the layouts reserve above the page. */
const NEW_DESIGN_STRIP_HEIGHT = 40;

const NewDesignBannerCard = lazy(() => import('./NewDesignBannerCard'));

/**
 * "Try the new design" offer in the classic shell: a slim notice strip across the top of the window, like Discord's
 * notice bar. It registers as top chrome (BottomChromeContext, like the incoming-call banner), so every layout
 * starts below it: the desktop rail and page, the tablet split view and the phone app bar. It takes room instead
 * of floating over anything. Web only (the desktop app does not show real screens in the new shell yet), and only
 * until "Try it" or "No thanks" (the ×) is chosen. "Try it" turns the account setting on, which switches the shell
 * at once; "No thanks" is remembered in this browser.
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
  // Below the offline strip and the incoming-call banner when those show.
  const top = useTopChromeOffset(TOP_CHROME_ORDER.NEW_DESIGN);
  useChromeItem({
    id: 'new-design-strip',
    edge: 'top',
    order: TOP_CHROME_ORDER.NEW_DESIGN,
    height: NEW_DESIGN_STRIP_HEIGHT,
    enabled: wanted,
  });

  if (!wanted) return null;

  const onNoThanks = () => {
    dismissNewDesignBanner();
    setDismissed(true);
  };
  const onTry = () => {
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
  };

  return (
    <div
      role="region"
      aria-label="New design"
      data-testid="new-design-strip"
      style={{ position: 'fixed', top: top.css, left: 0, right: 0, height: NEW_DESIGN_STRIP_HEIGHT }}
    >
      <Suspense fallback={null}>
        <NewDesignBannerCard onTry={onTry} onNoThanks={onNoThanks} />
      </Suspense>
    </div>
  );
};
