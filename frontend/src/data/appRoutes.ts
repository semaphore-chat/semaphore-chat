/**
 * The paths `routes.tsx` serves, as route objects for react-router's `matchRoutes`.
 *
 * A mirror, not the router: `routes.tsx` imports the pages and components that `src/data` may not
 * (eslint.config.js, headlessPatterns), so it cannot be imported here. The paths are kept here
 * instead, and `__tests__/data/appRoutes.test.ts` walks the real route table from `routes.tsx` and
 * fails if the two sets differ, so a route added there cannot be silently absent here.
 *
 * `routes.tsx`'s `path="*"` (NotFoundPage) is deliberately left out: it would match every path,
 * and "not found" is not somewhere to send a user back to after signing in.
 */
import { matchRoutes, type RouteObject } from 'react-router-dom';

/** Every path pattern of `routes.tsx`, absolute and without the not-found wildcard. */
export const APP_ROUTE_PATHS: readonly string[] = [
  // Public
  '/login',
  '/register',
  '/forgot-password',
  '/reset-password',
  '/onboarding',
  '/join/:inviteCode',
  // Inside AuthGate
  '/debug/pwa',
  '/desktop-login',
  '/',
  '/direct-messages',
  '/direct-messages/:dmGroupId',
  '/notifications',
  '/friends',
  '/settings',
  '/settings/:section',
  '/admin',
  '/admin/users',
  '/admin/communities',
  '/admin/invites',
  '/admin/roles',
  '/admin/storage',
  '/admin/settings',
  '/admin/debug',
  '/debug/notifications',
  '/debug/design',
  '/profile',
  '/profile/edit',
  '/profile/:userId',
  '/community/create',
  '/community/:communityId',
  '/community/:communityId/edit',
  '/community/:communityId/settings',
  '/community/:communityId/settings/:section',
  '/community/:communityId/channel/:channelId',
  '/community/:communityId/channel/:channelId/search',
];

const APP_ROUTES: RouteObject[] = APP_ROUTE_PATHS.map((path) => ({ path }));

/** Whether `pathname` is one of the paths `routes.tsx` serves (a real route, not the 404). */
export function isAppRoutePath(pathname: string): boolean {
  return matchRoutes(APP_ROUTES, pathname) !== null;
}
