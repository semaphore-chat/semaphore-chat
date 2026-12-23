import { matchRoutes, type RouteObject } from 'react-router-dom';
import type { WidthRange } from '../kit/layout/breakpoints';
import { isAppRoutePath } from '../data/appRoutes';
import {
  CLASSIC_STATIC_PATHS,
  LOUNGE_FIXTURE_PREFIX,
  LOUNGE_ROUTES,
  NOT_FOUND_PATH,
  type LoungeParams,
  type LoungeRoute,
} from './loungeRoutes';

export type ShellChoice =
  | { readonly kind: 'classic' }
  | { readonly kind: 'lounge'; readonly route: LoungeRoute; readonly params: LoungeParams };

export type LoungeChoice = Extract<ShellChoice, { kind: 'lounge' }>;

export const CLASSIC: ShellChoice = Object.freeze({ kind: 'classic' });

export interface ChooseShellInput {
  pathname: string;
  /** The new design is on: the account setting, or this tab's preview override. */
  enabled: boolean;
  width: WidthRange;
  /**
   * The desktop app (`utils/platform`'s `isElectron()`): only the test fixtures (`/__lounge...`) may be the
   * new shell there. The real screens are web-only for now, at every width and zoom.
   */
  electron?: boolean;
  /**
   * The test fixtures (`/__lounge...`) may show: this tab asked for the new design itself (`?design=lounge`). The
   * account setting alone never opens them.
   */
  fixtures?: boolean;
  routes?: readonly LoungeRoute[];
}

/** The route table chooseShell ranks: the registered routes, then the old shell's static siblings. */
type RankedRoute = RouteObject & { readonly lounge: LoungeRoute | null };

/** Built per call: a handful of entries, and the registry is read as it is now (tests change it in place). */
function rankedTable(routes: readonly LoungeRoute[]): RankedRoute[] {
  return [
    // The wildcard never joins the ranking: it would outrank nothing but would catch every known old-shell path.
    ...routes.filter((route) => route.path !== NOT_FOUND_PATH).map((route) => ({ path: route.path, lounge: route })),
    ...CLASSIC_STATIC_PATHS.map((path) => ({ path, lounge: null })),
  ];
}

/**
 * Which shell shows `pathname`. Pure.
 *
 * With the new design off the answer is the old shell, before anything else is
 * looked at. Otherwise the registered routes and the old shell's static siblings
 * (`CLASSIC_STATIC_PATHS`) are ranked as React Router ranks the old shell's own
 * table (a static segment beats a param; equal ranks keep their order), and the
 * best whole-path match decides: the old shell for a static sibling, the new
 * shell for a registered route converted at this width, the old shell if not.
 * A path nothing matches is the old shell's, unless it is one neither shell
 * serves: then the new shell's not-found route (`NOT_FOUND_PATH`), never the
 * old shell's, and never a fixture's. In the desktop app only a fixture can be
 * the new shell, and a fixture shows only with `fixtures`. A channel route is the new shell's whatever the channel's
 * type: the screen picks the chat or the room. A conversation is the new
 * shell's whether or not its call runs: the call shows inline, at its top.
 */
export function chooseShell({
  pathname,
  enabled,
  width,
  electron = false,
  fixtures = false,
  routes = LOUNGE_ROUTES,
}: ChooseShellInput): ShellChoice {
  if (!enabled) {
    return CLASSIC;
  }
  const matches = matchRoutes(rankedTable(routes), pathname);
  const match = matches?.[matches.length - 1];
  const route = match ? (match.route as RankedRoute).lounge : null;
  if (!match || route === null) {
    const fallback = routes.find((candidate) => candidate.path === NOT_FOUND_PATH) ?? null;
    // A known old-shell route keeps its page; the fixture prefix is the old shell's 404; Electron has no real screen.
    if (
      fallback === null ||
      !fallback.widths.includes(width) ||
      electron ||
      pathname.startsWith(LOUNGE_FIXTURE_PREFIX) ||
      isAppRoutePath(pathname)
    ) {
      return CLASSIC;
    }
    return { kind: 'lounge', route: fallback, params: {} };
  }
  if (!route.widths.includes(width)) {
    return CLASSIC;
  }
  const fixture = route.path.startsWith(LOUNGE_FIXTURE_PREFIX);
  if (fixture ? !fixtures : electron) {
    return CLASSIC;
  }
  return { kind: 'lounge', route, params: match.params };
}
