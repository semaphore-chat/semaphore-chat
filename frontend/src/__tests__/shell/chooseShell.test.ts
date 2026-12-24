/**
 * chooseShell: which of the shell's screens a path shows. The route table is read from the real routes.tsx, so
 * every route the app has is checked.
 */
import { describe, it, expect } from 'vitest';
import { createRoutesFromChildren, matchPath, matchRoutes, type RouteObject } from 'react-router-dom';
import type { ReactElement } from 'react';
import { AppRoutes } from '../../routes';
import { AuthRoute } from '../../shell/AuthRoute';
import { chooseShell } from '../../shell/chooseShell';
import {
  CHANNEL_CHAT_PATH,
  CHANNEL_SEARCH_PATH,
  COMMUNITY_EDIT_PATH,
  HOME_PATH,
  OWN_PROFILE_EDIT_PATH,
  OWN_PROFILE_PATH,
  USER_PROFILE_PATH,
  COMMUNITIES_PATH,
  COMMUNITY_HOME_PATH,
  COMMUNITY_SETTINGS_PATH,
  COMMUNITY_SETTINGS_SECTION_PATH,
  CREATE_COMMUNITY_PATH,
  DM_CONVERSATION_PATH,
  INBOX_PATH,
  FRIENDS_PATH,
  MENTIONS_PATH,
  LOUNGE_CHAT_FIXTURE_PATH,
  LOUNGE_SETTINGS_FIXTURE_PATH,
  LOUNGE_SETTINGS_SECTION_FIXTURE_PATH,
  LOUNGE_STAGE_FIXTURE_PATH,
  LOUNGE_COMMUNITY_FIXTURE_PATH,
  LOUNGE_FIXTURE_PREFIX,
  LOUNGE_MARKER_PATH,
  LOUNGE_ROUTES,
  NOT_FOUND_PATH,
  USER_SETTINGS_PATH,
  USER_SETTINGS_SECTION_PATH,
  INSTANCE_ADMIN_PATH,
  INSTANCE_ADMIN_USERS_PATH,
  INSTANCE_ADMIN_COMMUNITIES_PATH,
  INSTANCE_ADMIN_INVITES_PATH,
  INSTANCE_ADMIN_ROLES_PATH,
  INSTANCE_ADMIN_STORAGE_PATH,
  INSTANCE_ADMIN_SETTINGS_PATH,
  loungeChatFixturePath,
  loungeCommunityFixturePath,
  type LoungeRoute,
} from '../../shell/loungeRoutes';
import { INBOX_PATH as DATA_INBOX_PATH, MENTIONS_PATH as DATA_MENTIONS_PATH, dmConversationPath } from '../../data/inbox';

/** Every route object of the app, from routes.tsx. */
function appRoutes(): RouteObject[] {
  const element = AppRoutes({}) as ReactElement<{ children: ReactElement }>;
  return createRoutesFromChildren(element.props.children);
}

/** Every path in the route table, absolute, with `:params` filled in so it can be matched like a URL. */
function concretePaths(routes: RouteObject[], parent = ''): string[] {
  const out: string[] = [];
  for (const route of routes) {
    const joined = route.path === undefined ? parent : route.path.startsWith('/') ? route.path : `${parent.replace(/\/$/, '')}/${route.path}`;
    const concrete = joined.replace(/:(\w+)/g, 'x-$1').replace(/\*$/, 'some/unknown/page') || '/';
    if (route.path !== undefined || route.index) out.push(concrete);
    if (route.children) out.push(...concretePaths(route.children, joined));
  }
  return [...new Set(out)];
}

const fakeLoad: LoungeRoute['load'] = () =>
  Promise.resolve({ default: { template: 'bare', Body: () => null, useTitle: () => null } });

describe('chooseShell', () => {
  const paths = concretePaths(appRoutes());
  const routeOf = (pathname: string, fixtures = false) => chooseShell({ pathname, fixtures })?.route.path ?? null;

  /** The pages shown without the shell: developers' and admins' debug pages. */
  const DEBUG = /^\/(debug\/|admin\/debug$)/;

  /** The pages outside the app shell: routes.tsx gives them an `AuthRoute`, so `chooseShell` never sees them. */
  function authPaths(routes: RouteObject[] = appRoutes()): string[] {
    return routes.flatMap((route) => {
      const element = route.element as ReactElement<{ children?: ReactElement }> | undefined;
      const inner = element?.props.children ?? element;
      const own = inner?.type === AuthRoute && route.path !== undefined ? [`/${route.path.replace(/^\//, '')}`] : [];
      return [...own, ...authPaths(route.children ?? [])];
    });
  }

  it('reads a real route table', () => {
    expect(paths).toEqual(expect.arrayContaining(['/', '/settings', '/community/x-communityId/channel/x-channelId', '/login']));
    expect(paths.length).toBeGreaterThan(30);
  });

  it('only a debug page shows without the shell (every route of routes.tsx)', () => {
    const auth = authPaths().map((path) => path.replace(/:(\w+)/g, 'x-$1'));
    expect(auth).toContain('/login');
    const bare = paths.filter((pathname) => !auth.includes(pathname) && routeOf(pathname) === null);
    expect(bare.sort()).toEqual(['/admin/debug', '/debug/notifications', '/debug/pwa']);
    for (const pathname of bare) expect(pathname).toMatch(DEBUG);
  });

  it('every other signed-in route of routes.tsx has a screen of its own pattern', () => {
    const table = appRoutes();
    const fullPattern = (pathname: string) =>
      (matchRoutes(table, pathname) ?? [])
        .map((match) => match.route.path)
        .filter((path): path is string => path !== undefined)
        .reduce((joined, path) => (path === '*' ? '*' : path.startsWith('/') ? path : `${joined.replace(/\/$/, '')}/${path}`), '');
    const auth = authPaths().map((path) => path.replace(/:(\w+)/g, 'x-$1'));
    const samples = [...paths, '/community/create', '/community/x/edit', '/community/x/settings/invites', '/community/x/channel/y'];
    let claimed = 0;
    for (const pathname of samples.filter((path) => !auth.includes(path) && !DEBUG.test(path))) {
      const route = routeOf(pathname);
      if (route === NOT_FOUND_PATH) continue;
      claimed += 1;
      expect(fullPattern(pathname), pathname).toBe(route);
    }
    expect(claimed).toBeGreaterThan(20);
  });

  it.each([
    ['/', HOME_PATH],
    ['/friends', FRIENDS_PATH],
    [INBOX_PATH, INBOX_PATH],
    [MENTIONS_PATH, MENTIONS_PATH],
    ['/profile', OWN_PROFILE_PATH],
    ['/profile/edit', OWN_PROFILE_EDIT_PATH],
    ['/profile/u-1', USER_PROFILE_PATH],
    ['/community/c-1/edit', COMMUNITY_EDIT_PATH],
    ['/community/create', CREATE_COMMUNITY_PATH],
    ['/community/CREATE/', CREATE_COMMUNITY_PATH],
    [COMMUNITIES_PATH, COMMUNITIES_PATH],
    ['/admin/users', INSTANCE_ADMIN_USERS_PATH],
    ['/settings/voice', USER_SETTINGS_SECTION_PATH],
    ['/no/such/page', NOT_FOUND_PATH],
    // Removed with the old design's switch.
    ['/debug/design', NOT_FOUND_PATH],
  ])('%s shows the screen of %s', (pathname, path) => {
    expect(routeOf(pathname)).toBe(path);
  });

  it('extracts the params of the matched pattern', () => {
    expect(chooseShell({ pathname: '/direct-messages/dm-1' })).toMatchObject({
      route: { path: DM_CONVERSATION_PATH },
      params: { dmGroupId: 'dm-1' },
    });
    expect(chooseShell({ pathname: '/community/c-1/settings/invites' })).toMatchObject({
      route: { path: COMMUNITY_SETTINGS_SECTION_PATH },
      params: { communityId: 'c-1', section: 'invites' },
    });
    expect(chooseShell({ pathname: '/community/c-1/channel/ch-2/search' })).toMatchObject({
      route: { path: CHANNEL_SEARCH_PATH },
      params: { communityId: 'c-1', channelId: 'ch-2' },
    });
  });

  it('the ranking bites: a plain match would take /community/create for the community home; chooseShell does not', () => {
    const both: LoungeRoute[] = [
      { path: '/community/:communityId', load: fakeLoad },
      { path: '/community/create', load: fakeLoad },
    ];
    expect(matchPath('/community/:communityId', '/community/create')).not.toBeNull();
    expect(chooseShell({ pathname: '/community/create', routes: both })?.route.path).toBe('/community/create');
  });

  it('matches the whole path, and the first registered route of equal rank wins', () => {
    const first: LoungeRoute = { path: '/a/:x', load: fakeLoad };
    const second: LoungeRoute = { path: '/a/:y', load: fakeLoad };
    expect(chooseShell({ pathname: '/a/1', routes: [first, second] })?.route).toBe(first);
    expect(routeOf('/community/c-1/channel/ch-2/more')).toBe(NOT_FOUND_PATH);
  });

  it('a fixture shows only when the tab asked for it, and is not found otherwise', () => {
    for (const pathname of [LOUNGE_MARKER_PATH, loungeCommunityFixturePath('c-1'), loungeChatFixturePath('c-1', 'ch-2')]) {
      expect(routeOf(pathname), pathname).toBe(NOT_FOUND_PATH);
      expect(routeOf(pathname, true)?.startsWith(LOUNGE_FIXTURE_PREFIX), pathname).toBe(true);
    }
    expect(routeOf('/__lounge/settings/notifications', true)).toBe(LOUNGE_SETTINGS_SECTION_FIXTURE_PATH);
    expect(routeOf('/__lounge/community/c-1/room/vc-1', true)).toBe(LOUNGE_STAGE_FIXTURE_PATH);
  });
});

describe('the registry (LOUNGE_ROUTES)', () => {
  const table = appRoutes();

  it('has unique paths', () => {
    const registered = LOUNGE_ROUTES.map((route) => route.path);
    expect(new Set(registered).size).toBe(registered.length);
  });

  it('registers the fixtures, the community home, the channel chat and search, the user settings, the inbox, the friends page, a community\'s settings, create, every admin page, the communities list and the not-found fallback', () => {
    expect(LOUNGE_ROUTES.map((route) => route.path)).toEqual([
      LOUNGE_MARKER_PATH,
      LOUNGE_COMMUNITY_FIXTURE_PATH,
      LOUNGE_CHAT_FIXTURE_PATH,
      LOUNGE_SETTINGS_FIXTURE_PATH,
      LOUNGE_SETTINGS_SECTION_FIXTURE_PATH,
      LOUNGE_STAGE_FIXTURE_PATH,
      COMMUNITY_HOME_PATH,
      CHANNEL_CHAT_PATH,
      CHANNEL_SEARCH_PATH,
      USER_SETTINGS_PATH,
      USER_SETTINGS_SECTION_PATH,
      INBOX_PATH,
      DM_CONVERSATION_PATH,
      MENTIONS_PATH,
      FRIENDS_PATH,
      COMMUNITY_SETTINGS_PATH,
      COMMUNITY_SETTINGS_SECTION_PATH,
      CREATE_COMMUNITY_PATH,
      INSTANCE_ADMIN_PATH,
      INSTANCE_ADMIN_USERS_PATH,
      INSTANCE_ADMIN_COMMUNITIES_PATH,
      INSTANCE_ADMIN_INVITES_PATH,
      INSTANCE_ADMIN_ROLES_PATH,
      INSTANCE_ADMIN_STORAGE_PATH,
      INSTANCE_ADMIN_SETTINGS_PATH,
      COMMUNITIES_PATH,
      HOME_PATH,
      OWN_PROFILE_PATH,
      OWN_PROFILE_EDIT_PATH,
      USER_PROFILE_PATH,
      COMMUNITY_EDIT_PATH,
      NOT_FOUND_PATH,
    ]);
  });

  it('the inbox: the inbox left island beside a centre, the list on a phone, no right island', async () => {
    const load = async (path: string) => (await LOUNGE_ROUTES.find((route) => route.path === path)!.load()).default;
    for (const path of [INBOX_PATH, MENTIONS_PATH]) {
      expect(await load(path)).toMatchObject({ template: 'threeIslands', place: 'inbox', phonePane: 'left', right: null });
    }
    // The registry's paths are the data layer's (loungeRoutes stays type-only, so it cannot import them).
    expect(INBOX_PATH).toBe(DATA_INBOX_PATH);
    expect(MENTIONS_PATH).toBe(DATA_MENTIONS_PATH);
  });

  it('the conversation: three islands on the inbox, the chat on a phone, the other person or the members in the right island', async () => {
    const route = LOUNGE_ROUTES.find((candidate) => candidate.path === DM_CONVERSATION_PATH)!;
    const { default: screen } = await route.load();
    expect(screen).toMatchObject({ template: 'threeIslands', place: 'inbox', phonePane: 'centre', rightLabel: 'Details' });
    if (screen.template !== 'threeIslands') return;
    expect(typeof screen.right).toBe('function');
    expect(screen.links).toBeUndefined();
    // The DM conversation's route is the data layer's too.
    expect(DM_CONVERSATION_PATH).toBe('/direct-messages/:dmGroupId');
    expect(dmConversationPath('dm-1')).toBe('/direct-messages/dm-1');
  });

  it('the settings and stage fixtures: their templates, the section path a phone shows as content', async () => {
    const load = async (path: string) => (await LOUNGE_ROUTES.find((route) => route.path === path)!.load()).default;
    const list = await load(LOUNGE_SETTINGS_FIXTURE_PATH);
    const section = await load(LOUNGE_SETTINGS_SECTION_FIXTURE_PATH);
    const stage = await load(LOUNGE_STAGE_FIXTURE_PATH);
    expect(list).toMatchObject({ template: 'settings', place: 'none', phonePane: 'nav' });
    expect(section).toMatchObject({ template: 'settings', place: 'none', phonePane: 'content' });
    expect(stage).toMatchObject({ template: 'stage', place: 'community' });
    expect(chooseShell({ pathname: '/__lounge/settings/notifications', fixtures: true })).toMatchObject({
      params: { section: 'notifications' },
    });
    // The room path is its own pattern, never the chat fixture's.
    expect(chooseShell({ pathname: '/__lounge/community/c-1/room/vc-1', fixtures: true })).toMatchObject({
      route: { path: LOUNGE_STAGE_FIXTURE_PATH },
    });
  });

  it('the channel route: byChannel, the chat fixture as its chat without links, the stage as its room', async () => {
    const real = (await LOUNGE_ROUTES.find((route) => route.path === CHANNEL_CHAT_PATH)!.load()).default;
    const fixture = (await LOUNGE_ROUTES.find((route) => route.path === LOUNGE_CHAT_FIXTURE_PATH)!.load()).default;
    expect(real.template).toBe('byChannel');
    if (real.template !== 'byChannel') return;
    const { links: _links, ...fixtureWithoutLinks } = fixture as Extract<typeof fixture, { template: 'threeIslands' }>;
    expect(real.chat).toEqual(fixtureWithoutLinks);
    expect(real.stage).toMatchObject({ template: 'stage', place: 'community' });
    expect(typeof real.useKind).toBe('function');
  });

  it('the community home: threeIslands, community, left pane on a phone, the redirecting centre, the members island, no links', async () => {
    const route = LOUNGE_ROUTES.find((candidate) => candidate.path === COMMUNITY_HOME_PATH)!;
    const { default: screen } = await route.load();
    const { CommunityRedirect } = await import('../../shell/lounge/screens/CommunityRedirect');
    expect(screen).toMatchObject({ template: 'threeIslands', place: 'community', phonePane: 'left', Centre: CommunityRedirect, right: 'members' });
    expect(screen.template === 'threeIslands' && screen.links).toBeUndefined();
  });

  it("every registered real path is an old screen in routes.tsx (or is new-only), and the fixtures are the old shell's not-found page", () => {
    // Added in the Lounge; the classic shell has no page at these paths (it shows its own not-found page).
    const newOnly = new Set([COMMUNITIES_PATH, NOT_FOUND_PATH]);
    for (const route of LOUNGE_ROUTES) {
      if (route.path.startsWith(LOUNGE_FIXTURE_PREFIX)) {
        const sample = route.path.replace(/:(\w+)/g, 'x-$1');
        const matches = matchRoutes(table, sample) ?? [];
        expect(matches[matches.length - 1]?.route.path, `the fixture ${route.path} falls through to *`).toBe('*');
        continue;
      }
      if (newOnly.has(route.path)) continue;
      const sample = route.path.replace(/:(\w+)/g, 'x-$1');
      const matches = matchRoutes(table, sample) ?? [];
      const leaf = matches[matches.length - 1]?.route;
      expect(leaf?.path, `${route.path} must exist in routes.tsx`).not.toBe('*');
      expect(leaf, `${route.path} must exist in routes.tsx`).toBeDefined();
    }
  });

  it('the channel search: threeIslands on the community, the centre at every width, no right island', async () => {
    const route = LOUNGE_ROUTES.find((candidate) => candidate.path === CHANNEL_SEARCH_PATH)!;
    const { default: screen } = await route.load();
    expect(screen).toMatchObject({ template: 'threeIslands', place: 'community', phonePane: 'centre', right: null });
    if (screen.template !== 'threeIslands') return;
    expect(screen.links).toBeUndefined();
    expect(typeof screen.useTitle).toBe('function');
  });

  it('the communities list and the not-found page: one centred column (bare), no links', async () => {
    for (const path of [COMMUNITIES_PATH, NOT_FOUND_PATH]) {
      const { default: screen } = await LOUNGE_ROUTES.find((candidate) => candidate.path === path)!.load();
      expect(screen.template, path).toBe('bare');
      if (screen.template !== 'bare') continue;
      expect(typeof screen.useTitle, path).toBe('function');
    }
  });

  it('only a fixture sets `links`: a real screen links to the app\'s routes', async () => {
    expect(await routesSettingLinksOutsideFixtures(LOUNGE_ROUTES)).toEqual([]);
    // The rule bites: a real route whose descriptor sets links is reported.
    const realWithLinks: LoungeRoute = {
      path: '/community/:communityId',
      load: async () => ({
        default: {
          template: 'threeIslands',
          place: 'community',
          phonePane: 'left',
          Centre: null,
          right: 'members',
          useTitle: () => null,
          links: { community: (id: string) => `#/x/${id}`, channel: (c: string, ch: string) => `#/x/${c}/${ch}` },
        },
      }),
    };
    expect(await routesSettingLinksOutsideFixtures([...LOUNGE_ROUTES, realWithLinks])).toEqual(['/community/:communityId']);
  });

  it('the community fixture keeps its dock and sheet on the fixture', async () => {
    const route = LOUNGE_ROUTES.find((candidate) => candidate.path === LOUNGE_COMMUNITY_FIXTURE_PATH)!;
    const { default: screen } = await route.load();
    expect(screen.template).toBe('threeIslands');
    if (screen.template !== 'threeIslands') return;
    expect(screen.links?.community('c-2')).toBe(`#${loungeCommunityFixturePath('c-2')}`);
    expect(screen.links?.channel('c-2', 'ch-3')).toBe(`#${loungeChatFixturePath('c-2', 'ch-3')}`);
    expect(screen).toMatchObject({ place: 'community', phonePane: 'left', right: 'members' });
  });

  it('the chat fixture: threeIslands, community, the centre on a phone, its own members, fixture links', async () => {
    const route = LOUNGE_ROUTES.find((candidate) => candidate.path === LOUNGE_CHAT_FIXTURE_PATH)!;
    const { default: screen } = await route.load();
    expect(screen).toMatchObject({ template: 'threeIslands', place: 'community', phonePane: 'centre', rightLabel: 'Members' });
    if (screen.template !== 'threeIslands') return;
    expect(typeof screen.right).toBe('function');
    expect(screen.links?.channel('c-1', 'ch-2')).toBe(`#${loungeChatFixturePath('c-1', 'ch-2')}`);
  });

  it('every screen loads from shell/lounge/screens/', () => {
    for (const route of LOUNGE_ROUTES) {
      expect(route.load.toString()).toMatch(/lounge\/screens\//);
    }
  });
});

/** The registered paths outside `/__lounge` whose descriptor sets `links` (only a fixture may). */
async function routesSettingLinksOutsideFixtures(routes: readonly LoungeRoute[]): Promise<string[]> {
  const offenders: string[] = [];
  for (const route of routes) {
    if (route.path.startsWith(LOUNGE_FIXTURE_PREFIX)) continue;
    const { default: screen } = await route.load();
    const parts = screen.template === 'byChannel' ? [screen.chat, screen.stage] : screen.template === 'bare' ? [] : [screen];
    if (parts.some((part) => part.links !== undefined)) offenders.push(route.path);
  }
  return offenders;
}
