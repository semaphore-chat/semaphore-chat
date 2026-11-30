/**
 * The route paths `safeReturnTo` accepts (data/appRoutes.ts) are a mirror of routes.tsx, which
 * src/data may not import. This walks the real route table and fails if the two differ, so a route
 * added to routes.tsx (or removed from it) cannot leave the mirror stale.
 */
import { describe, it, expect } from 'vitest';
import { createRoutesFromChildren, type RouteObject } from 'react-router-dom';
import type { ReactElement } from 'react';
import { AppRoutes } from '../../routes';
import { APP_ROUTE_PATHS, isAppRoutePath } from '../../data/appRoutes';

/** Every path pattern of the real table, absolute (`/` + relative children), without `*`. */
function routePatterns(routes: RouteObject[], parent = ''): string[] {
  const patterns: string[] = [];
  for (const route of routes) {
    const full =
      route.path === undefined
        ? parent
        : route.path.startsWith('/')
          ? route.path
          : `${parent.replace(/\/$/, '')}/${route.path}`;
    const isPathless = route.path === undefined && route.index !== true;
    if (!isPathless && route.path !== '*') patterns.push(full);
    patterns.push(...routePatterns(route.children ?? [], full));
  }
  return patterns;
}

function appRoutePatterns(): string[] {
  const element = AppRoutes({}) as ReactElement<{ children: ReactElement }>;
  return routePatterns(createRoutesFromChildren(element.props.children));
}

describe('the app route mirror', () => {
  it('is exactly the paths routes.tsx serves, minus the not-found wildcard', () => {
    expect([...new Set(appRoutePatterns())].sort()).toEqual([...APP_ROUTE_PATHS].sort());
  });

  it('matches a route and not the wildcard', () => {
    expect(isAppRoutePath('/settings')).toBe(true);
    expect(isAppRoutePath('/settings/appearance')).toBe(true);
    expect(isAppRoutePath('/community/x/channel/y')).toBe(true);
    expect(isAppRoutePath('/')).toBe(true);
    // routes.tsx's `*` (NotFoundPage) is not a destination.
    expect(isAppRoutePath('/nope-not-a-route')).toBe(false);
  });
});
