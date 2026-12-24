import { useContext } from 'react';
import { UNSAFE_NavigationContext, useLocation, type Location } from 'react-router-dom';

/**
 * Whether the address has moved on from the one this render shows. A navigation is a transition, so while the next
 * screen loads, `useLocation` in the one still on screen is the old address; the router's history already has the new
 * one. Read during render, so it answers for the render at hand and does not cause one.
 */
export function useUrlLeft(): boolean {
  const { pathname } = useLocation();
  const { navigator } = useContext(UNSAFE_NavigationContext);
  // Typed as `Navigator` (no `location`), but the router's own routers pass their history.
  const now = (navigator as { location?: Location }).location;
  return now !== undefined && now.pathname !== pathname;
}
