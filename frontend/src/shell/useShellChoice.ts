import { useEffect, useMemo } from 'react';
import { useLocation } from 'react-router-dom';
import { chooseShell, type LoungeChoice } from './chooseShell';
import { useFixturesOpen } from './fixtureAccess';

/**
 * The shell's screen for the current location (chooseShell). The screen's chunk is preloaded, so a first entry goes straight to it, without a blank frame between.
 */
export function useShellChoice(): LoungeChoice {
  const { pathname, search } = useLocation();
  const fixtures = useFixturesOpen(search);
  const choice = useMemo(() => chooseShell({ pathname, fixtures }), [pathname, fixtures]);
  const route = choice.route;

  useEffect(() => {
    // A failure here is retried by the frame's own load, which shows it.
    route.load().catch(() => undefined);
  }, [route]);

  return choice;
}
