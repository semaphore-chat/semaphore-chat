import { matchRoutes, type RouteObject } from 'react-router-dom';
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
 * Which of the shell's screens shows `pathname`. Pure.
 *
 * The registered routes are ranked as React Router ranks (a static segment beats a param; equal ranks keep their
 * order) and the best whole-path match wins. Everything else, a fixture that was not asked for included, is the
 * not-found screen.
 */
export function chooseShell({ pathname, fixtures = false, routes = LOUNGE_ROUTES }: ChooseShellInput): LoungeChoice {
  // Built per call: the registry is read as it is now (tests change it in place). The wildcard never joins the
  // ranking: it is the answer when nothing else matched.
  const table: RankedRoute[] = routes
    .filter((route) => route.path !== NOT_FOUND_PATH)
    .map((route) => ({ path: route.path, lounge: route }));
  const matches = matchRoutes(table, pathname);
  const match = matches?.[matches.length - 1];
  const route = match ? (match.route as RankedRoute).lounge : null;
  if (match && route && (fixtures || !route.path.startsWith(LOUNGE_FIXTURE_PREFIX))) {
    return { route, params: match.params };
  }
  // A route table without its own not-found entry (a test's) gets the app's.
  const isNotFound = (candidate: LoungeRoute) => candidate.path === NOT_FOUND_PATH;
  return { route: routes.find(isNotFound) ?? LOUNGE_ROUTES.find(isNotFound)!, params: {} };
}
