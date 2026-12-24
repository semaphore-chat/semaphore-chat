/**
 * The shell's test fixtures (`/__lounge...`) show only to a tab that asked for them: `#/<any path>?design=lounge`
 * opens them for this tab (the E2E specs use it). App removes the parameter from the URL; any other value of it
 * means nothing. Kept in sessionStorage, so a reload keeps them, until the session ends; with storage unavailable, for the page's
 * lifetime. The key and value are the ones earlier versions used for the design preview (the specs read them).
 */
import { useContext, useEffect } from 'react';
import { UNSAFE_NavigationContext, useLocation, useNavigate, type Location } from 'react-router-dom';

export const FIXTURES_KEY = 'semaphore-design-preview';
const PARAM = 'design';
const PARAM_VALUE = 'lounge';

let memory = false;

const asksForFixtures = (search: string): boolean => new URLSearchParams(search).get(PARAM) === PARAM_VALUE;

function openFixtures(): void {
  memory = true;
  try {
    window.sessionStorage.setItem(FIXTURES_KEY, PARAM_VALUE);
  } catch {
    // Storage unavailable: `memory` holds it for this page.
  }
}

export function closeFixtures(): void {
  memory = false;
  try {
    window.sessionStorage.removeItem(FIXTURES_KEY);
  } catch {
    // Storage unavailable: nothing was saved.
  }
}

function readFixturesOpen(): boolean {
  try {
    return memory || window.sessionStorage.getItem(FIXTURES_KEY) === PARAM_VALUE;
  } catch {
    return memory;
  }
}

/** Whether the fixtures show: already open, or asked for by the URL App has not cleaned yet. */
export function useFixturesOpen(search: string): boolean {
  return asksForFixtures(search) || readFixturesOpen();
}

/** Applies a `?design=` parameter and removes it. Mounted in App, above the sign-in gate, so it survives the login. */
export function useFixtureParam(): void {
  const location = useLocation();
  const navigate = useNavigate();
  // The router's history: its `location` is the current one when the effect runs, which can be
  // newer than the one this component rendered with (a child navigated in the same commit).
  const { navigator } = useContext(UNSAFE_NavigationContext);
  useEffect(() => {
    if (!new URLSearchParams(location.search).has(PARAM)) return;
    if (asksForFixtures(location.search)) openFixtures();
    // Remove the parameter from the location as it is now, not as it was rendered: never undo
    // another component's navigation. If the router has moved on, the parameter is gone already.
    const current = (navigator as unknown as { location?: Location }).location ?? location;
    const params = new URLSearchParams(current.search);
    if (!params.has(PARAM)) return;
    params.delete(PARAM);
    const search = params.toString();
    navigate(
      { pathname: current.pathname, search: search ? `?${search}` : '', hash: current.hash },
      { replace: true, state: current.state },
    );
  }, [location, navigate, navigator]);
}
