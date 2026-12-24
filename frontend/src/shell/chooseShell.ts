import { matchRoutes, type RouteObject } from 'react-router-dom';
import { isAppRoutePath } from '../data/appRoutes';
import {
  LOUNGE_FIXTURE_PREFIX,
  LOUNGE_ROUTES,
  NOT_FOUND_PATH,
  type LoungeParams,
  type LoungeRoute,
} from './loungeRoutes';

export interface LoungeChoice {
  readonly route: LoungeRoute;
  readonly params: LoungeParams;
}

export interface ChooseShellInput {
  pathname: string;
  /** This tab asked for the test fixtures (`/__lounge...`, see fixtureAccess); without it they are not found. */
  fixtures?: boolean;
  routes?: readonly LoungeRoute[];
}

type RankedRoute = RouteObject & { readonly lounge: LoungeRoute };

/**
 * Which of the shell's screens shows `pathname`, or null for a page shown without the shell. Pure.
 *
 * The registered routes are ranked as React Router ranks (a static segment beats a param; equal ranks keep their
 * order) and the best whole-path match wins. A route of the app that has no screen here (the debug pages) is null.
 * Everything else, a fixture that was not asked for included, is the not-found screen.
 */
export function chooseShell({ pathname, fixtures = false, routes = LOUNGE_ROUTES }: ChooseShellInput): LoungeChoice | null {
  // Built per call: the registry is read as it is now (tests change it in place). The wildcard never joins the
  // ranking: it would catch the pages that have no screen.
  const table: RankedRoute[] = routes
    .filter((route) => route.path !== NOT_FOUND_PATH)
    .map((route) => ({ path: route.path, lounge: route }));
  const matches = matchRoutes(table, pathname);
  const match = matches?.[matches.length - 1];
  const route = match ? (match.route as RankedRoute).lounge : null;
  if (match && route && (fixtures || !route.path.startsWith(LOUNGE_FIXTURE_PREFIX))) {
    return { route, params: match.params };
  }
  if (!route && isAppRoutePath(pathname)) return null;
  const notFound = routes.find((candidate) => candidate.path === NOT_FOUND_PATH);
  return notFound ? { route: notFound, params: {} } : null;
}
