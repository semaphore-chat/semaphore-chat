/**
 * chooseShell: the pure decision between the old shell and the new design's.
 * The route table is read from the real routes.tsx, so "setting off is the old
 * shell everywhere" is checked over every route the app has.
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
  CLASSIC_STATIC_PATHS,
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
import type { WidthRange } from '../../kit/layout/breakpoints';
import { INBOX_PATH as DATA_INBOX_PATH, MENTIONS_PATH as DATA_MENTIONS_PATH, dmConversationPath } from '../../data/inbox';

const WIDTHS: WidthRange[] = ['phone', 'compact', 'wide'];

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

  it('reads a real route table', () => {
    expect(paths).toEqual(expect.arrayContaining(['/', '/settings', '/community/x-communityId/channel/x-channelId', '/login']));
    expect(paths.length).toBeGreaterThan(30);
  });

  it.each(WIDTHS)('with the new design off, every route of the app is the old shell at %s width', (width) => {
    for (const pathname of [...paths, LOUNGE_MARKER_PATH, loungeCommunityFixturePath('c-1')]) {
      expect(chooseShell({ pathname, enabled: false, width }), pathname).toEqual({ kind: 'classic' });
    }
  });


  /** The pages that may keep the old look: developers' and admins' debug pages. */
  const DEBUG = /^\/(debug\/|admin\/debug$)/;

  /**
   * The pages outside the app shell: routes.tsx gives them an `AuthRoute` (their own switch to the new design, see
   * AuthRoute.test.tsx), so `chooseShell` never sees them.
   */
  function authPaths(routes: RouteObject[] = appRoutes()): string[] {
    return routes.flatMap((route) => {
      const element = route.element as ReactElement<{ children?: ReactElement }> | undefined;
      const inner = element?.props.children ?? element;
      const own = inner?.type === AuthRoute && route.path !== undefined ? [`/${route.path.replace(/^\//, '')}`] : [];
      return [...own, ...authPaths(route.children ?? [])];
    });
  }

  it('with the new design on, only a debug page stays the old shell (every route of routes.tsx)', () => {
    const auth = authPaths().map((path) => path.replace(/:(\w+)/g, 'x-$1'));
    expect(auth).toContain('/login');
    const classic = (width: WidthRange) =>
      paths.filter((pathname) => !auth.includes(pathname) && chooseShell({ pathname, enabled: true, width }).kind === 'classic');
    for (const width of WIDTHS) {
      expect(classic(width).filter((pathname) => !DEBUG.test(pathname)), width).toEqual([]);
      // The walk saw the debug pages, so the filter above is not hiding an empty list.
      expect(classic(width).sort(), width).toEqual(['/admin/debug', '/debug/design', '/debug/notifications', '/debug/pwa']);
    }
  });

  it.each(WIDTHS)('with the new design on, the friends page is the new shell at %s width, and the old one in the desktop app', (width) => {
    expect(chooseShell({ pathname: '/friends', enabled: true, width })).toMatchObject({ kind: 'lounge', route: { path: '/friends' } });
    expect(chooseShell({ pathname: '/friends', enabled: true, width, electron: true })).toEqual({ kind: 'classic' });
  });

  it.each(WIDTHS)('with the new design on, the inbox and its Mentions tab are the new shell at %s width; a conversation is too, its call live or not', (width) => {
    expect(chooseShell({ pathname: INBOX_PATH, enabled: true, width })).toMatchObject({ kind: 'lounge', route: { path: INBOX_PATH } });
    expect(chooseShell({ pathname: MENTIONS_PATH, enabled: true, width })).toMatchObject({ kind: 'lounge', route: { path: MENTIONS_PATH } });
    expect(chooseShell({ pathname: '/direct-messages/dm-1', enabled: true, width })).toMatchObject({
      kind: 'lounge',
      route: { path: DM_CONVERSATION_PATH },
      params: { dmGroupId: 'dm-1' },
    });
    // The desktop app keeps every real route the old shell's.
    expect(chooseShell({ pathname: INBOX_PATH, enabled: true, width, electron: true })).toEqual({ kind: 'classic' });
    expect(chooseShell({ pathname: MENTIONS_PATH, enabled: true, width, electron: true })).toEqual({ kind: 'classic' });
    expect(chooseShell({ pathname: '/direct-messages/dm-1', enabled: true, width, electron: true })).toEqual({ kind: 'classic' });
  });

  it.each(WIDTHS)('with the new design on, every admin page is the new shell at %s width', (width) => {
    for (const pathname of ['/admin', '/admin/users', '/admin/communities', '/admin/invites', '/admin/roles', '/admin/storage', '/admin/settings']) {
      expect(chooseShell({ pathname, enabled: true, width }), pathname).toMatchObject({ kind: 'lounge' });
    }
    // The debug page was not converted: it stays the old shell's.
    expect(chooseShell({ pathname: '/admin/debug', enabled: true, width })).toEqual({ kind: 'classic' });
  });

  it.each(WIDTHS)('with the new design on, /community/:id is the new shell at %s width, with its community', (width) => {
    const choice = chooseShell({ pathname: '/community/c-1', enabled: true, width });
    expect(choice.kind === 'lounge' && choice.route.path).toBe(COMMUNITY_HOME_PATH);
    expect(choice.kind === 'lounge' && choice.params).toEqual({ communityId: 'c-1' });
    // A channel's search is the new shell's (with its own route); the community's edit page stays the old shell's.
    const search = chooseShell({ pathname: '/community/c-1/channel/ch-2/search', enabled: true, width });
    expect(search.kind === 'lounge' && search.route.path).toBe(CHANNEL_SEARCH_PATH);
    expect(search.kind === 'lounge' && search.params).toEqual({ communityId: 'c-1', channelId: 'ch-2' });
  });

  it.each([
    ['/', HOME_PATH],
    ['/profile', OWN_PROFILE_PATH],
    ['/profile/edit', OWN_PROFILE_EDIT_PATH],
    ['/profile/u-1', USER_PROFILE_PATH],
    ['/community/c-1/edit', COMMUNITY_EDIT_PATH],
  ])('the old address %s: the new shell at every width with the design on, else the old one', (pathname, path) => {
    for (const width of WIDTHS) {
      const choice = chooseShell({ pathname, enabled: true, width });
      expect(choice.kind === 'lounge' && choice.route.path, width).toBe(path);
      expect(chooseShell({ pathname, enabled: false, width }), width).toEqual({ kind: 'classic' });
      expect(chooseShell({ pathname, enabled: true, width, electron: true }), width).toEqual({ kind: 'classic' });
    }
  });

  it('/community/create is the new shell at every width, never taken for a community, except in Electron', () => {
    for (const width of WIDTHS) {
      for (const pathname of ['/community/create', '/community/create/', '/community/CREATE']) {
        const choice = chooseShell({ pathname, enabled: true, width });
        expect(choice.kind === 'lounge' && choice.route.path, `${pathname} at ${width}`).toBe(CREATE_COMMUNITY_PATH);
        expect(choice.kind === 'lounge' && choice.params, `${pathname} at ${width}`).toEqual({});
        expect(chooseShell({ pathname, enabled: true, width, electron: true })).toEqual({ kind: 'classic' });
      }
    }
  });

  it("a community's settings and their sections are the new shell at every width, except in Electron", () => {
    for (const width of WIDTHS) {
      const list = chooseShell({ pathname: '/community/c-1/settings', enabled: true, width });
      expect(list.kind === 'lounge' && list.route.path).toBe(COMMUNITY_SETTINGS_PATH);
      expect(list.kind === 'lounge' && list.params).toEqual({ communityId: 'c-1' });
      const section = chooseShell({ pathname: '/community/c-1/settings/invites', enabled: true, width });
      expect(section.kind === 'lounge' && section.route.path).toBe(COMMUNITY_SETTINGS_SECTION_PATH);
      expect(section.kind === 'lounge' && section.params).toEqual({ communityId: 'c-1', section: 'invites' });
      expect(chooseShell({ pathname: '/community/c-1/settings', enabled: true, width, electron: true })).toEqual({ kind: 'classic' });
      expect(chooseShell({ pathname: '/community/c-1/settings/overview', enabled: false, width })).toEqual({ kind: 'classic' });
    }
  });

  it('the user settings, voice and video included, are the new shell at every width, except in Electron', () => {
    for (const width of WIDTHS) {
      for (const pathname of [
        '/settings',
        '/settings/notifications',
        '/settings/voice',
        '/settings/appearance',
        '/settings/sessions',
      ]) {
        expect(chooseShell({ pathname, enabled: true, width }).kind, `${pathname} at ${width}`).toBe('lounge');
        expect(chooseShell({ pathname, enabled: true, width, electron: true }).kind).toBe('classic');
        expect(chooseShell({ pathname, enabled: false, width }).kind).toBe('classic');
      }
    }
    expect(CLASSIC_STATIC_PATHS).not.toContain('/settings/voice');
  });

  it("no Lounge route claims a path the old router gives to another route (every route of routes.tsx, and samples)", () => {
    const table = appRoutes();
    const fullPattern = (pathname: string) =>
      (matchRoutes(table, pathname) ?? [])
        .map((match) => match.route.path)
        .filter((path): path is string => path !== undefined)
        .reduce((joined, path) => (path === '*' ? '*' : path.startsWith('/') ? path : `${joined.replace(/\/$/, '')}/${path}`), '');
    const samples = [...paths, '/community/create', '/community/x/edit', '/community/x/settings', '/community/x/settings/invites', '/community/x/channel/y', '/community/x'];
    let claimed = 0;
    for (const pathname of samples) {
      for (const width of WIDTHS) {
        const choice = chooseShell({ pathname, enabled: true, width });
        if (choice.kind !== 'lounge' || choice.route.path.startsWith(LOUNGE_FIXTURE_PREFIX)) continue;
        claimed += 1;
        expect(fullPattern(pathname), `${pathname} at ${width}: the old router's leaf is the Lounge route's pattern`).toBe(choice.route.path);
      }
    }
    // The walk saw the real community home and create (so it bites).
    expect(claimed).toBeGreaterThan(0);
    // No old-shell route is a static sibling of a registered pattern now: /community/create is registered itself.
    expect(CLASSIC_STATIC_PATHS).toEqual([]);
  });

  it('the ranking bites: a plain match would take /community/create for the community home; chooseShell does not', () => {
    // The same match a plain matchPath makes; ranking the static create route above the param is what stops it.
    expect(matchPath({ path: COMMUNITY_HOME_PATH, end: true }, '/community/create')?.params).toEqual({ communityId: 'create' });
    const homeOnly: LoungeRoute[] = [{ path: COMMUNITY_HOME_PATH, widths: ['wide'], load: fakeLoad }];
    const both: LoungeRoute[] = [...homeOnly, { path: CREATE_COMMUNITY_PATH, widths: ['wide'], load: fakeLoad }];
    const choice = chooseShell({ pathname: '/community/create', enabled: true, width: 'wide', routes: both });
    expect(choice.kind === 'lounge' && choice.route.path).toBe(CREATE_COMMUNITY_PATH);
  });

  it('in Electron a real route is classic at every width; fixtures are unchanged', () => {
    for (const width of WIDTHS) {
      expect(chooseShell({ pathname: '/community/c-1', enabled: true, width, electron: true }), width).toEqual({ kind: 'classic' });
      expect(chooseShell({ pathname: LOUNGE_MARKER_PATH, enabled: true, fixtures: true, width, electron: true }).kind, width).toBe('lounge');
      expect(chooseShell({ pathname: loungeCommunityFixturePath('c-1'), enabled: true, fixtures: true, width, electron: true }).kind, width).toBe('lounge');
    }
    // Any real route a later PR registers is gated too.
    const routes: LoungeRoute[] = [{ path: '/settings', widths: ['phone', 'compact', 'wide'], load: fakeLoad }];
    expect(chooseShell({ pathname: '/settings', enabled: true, width: 'wide', electron: true, routes })).toEqual({ kind: 'classic' });
    expect(chooseShell({ pathname: '/settings', enabled: true, width: 'wide', electron: false, routes }).kind).toBe('lounge');
  });

  it('with the new design on, the marker is the new shell at every width', () => {
    for (const width of WIDTHS) {
      const choice = chooseShell({ pathname: '/__lounge', enabled: true, fixtures: true, width });
      expect(choice.kind).toBe('lounge');
      expect(choice.kind === 'lounge' && choice.route.path).toBe(LOUNGE_MARKER_PATH);
    }
  });

  it('with the new design on, the community fixture is the new shell at every width, with its community', () => {
    for (const width of WIDTHS) {
      const choice = chooseShell({ pathname: loungeCommunityFixturePath('c-1'), enabled: true, fixtures: true, width });
      expect(choice.kind === 'lounge' && choice.route.path).toBe(LOUNGE_COMMUNITY_FIXTURE_PATH);
      expect(choice.kind === 'lounge' && choice.params).toEqual({ communityId: 'c-1' });
    }
    // Deeper paths under a channel are nobody's fixture: the old shell's (an unknown page).
    expect(chooseShell({ pathname: '/__lounge/community/c-1/channel/ch-2/search', enabled: true, fixtures: true, width: 'wide' })).toEqual({ kind: 'classic' });
  });

  it('with the new design on, the chat fixture is the new shell at every width, with its community and channel', () => {
    for (const width of WIDTHS) {
      const choice = chooseShell({ pathname: loungeChatFixturePath('c-1', 'ch-2'), enabled: true, fixtures: true, width });
      expect(choice.kind === 'lounge' && choice.route.path).toBe(LOUNGE_CHAT_FIXTURE_PATH);
      expect(choice.kind === 'lounge' && choice.params).toEqual({ communityId: 'c-1', channelId: 'ch-2' });
    }
  });

  describe('the real channel route', () => {
    const pathname = '/community/c-1/channel/ch-2';

    it.each(WIDTHS)('is the new shell at %s width, with its community and channel', (width) => {
      const choice = chooseShell({ pathname, enabled: true, width });
      expect(choice.kind === 'lounge' && choice.route.path).toBe(CHANNEL_CHAT_PATH);
      expect(choice.kind === 'lounge' && choice.params).toEqual({ communityId: 'c-1', channelId: 'ch-2' });
    });

    it('is the old shell with the new design off at every width', () => {
      for (const width of WIDTHS) expect(chooseShell({ pathname, enabled: false, width }), width).toEqual({ kind: 'classic' });
    });

    it('is the old shell in Electron at every width', () => {
      for (const width of WIDTHS) {
        expect(chooseShell({ pathname, enabled: true, width, electron: true }), width).toEqual({ kind: 'classic' });
      }
      // The chat fixture is not gated.
      expect(chooseShell({ pathname: loungeChatFixturePath('c-1', 'ch-2'), enabled: true, fixtures: true, width: 'phone', electron: true }).kind).toBe('lounge');
    });

    it('matches the whole path: the channel search has its own route, and anything deeper is not found in the Lounge', () => {
      for (const width of WIDTHS) {
        const search = chooseShell({ pathname: `${pathname}/search`, enabled: true, width });
        expect(search.kind === 'lounge' && search.route.path, `${pathname}/search at ${width}`).toBe(CHANNEL_SEARCH_PATH);
      }
      for (const deeper of [`${pathname}/search/more`, `${pathname}/x`, '/community/c-1/channel', '/community/c-1/channels/ch-2']) {
        for (const width of WIDTHS) {
          const choice = chooseShell({ pathname: deeper, enabled: true, width });
          expect(choice.kind === 'lounge' && choice.route.path, `${deeper} at ${width}`).toBe(NOT_FOUND_PATH);
        }
      }
      // A trailing slash is the same route (as the old router has it).
      expect(chooseShell({ pathname: `${pathname}/`, enabled: true, width: 'phone' }).kind).toBe('lounge');
    });

    it('is the new shell whatever the channel type: a voice channel is not the old shell\'s any more', () => {
      for (const width of WIDTHS) {
        expect(chooseShell({ pathname: '/community/c-1/channel/v-1', enabled: true, width }).kind, width).toBe('lounge');
        expect(chooseShell({ pathname, enabled: true, width }).kind, width).toBe('lounge');
        expect(chooseShell({ pathname: '/community/v-1', enabled: true, width }).kind, width).toBe('lounge');
        expect(chooseShell({ pathname: loungeChatFixturePath('c-1', 'v-1'), enabled: true, fixtures: true, width }).kind, width).toBe('lounge');
      }
    });
  });

  it('a fixture is the new shell only with the ?design=lounge preview, not for the account setting alone', () => {
    for (const pathname of [LOUNGE_MARKER_PATH, loungeCommunityFixturePath('c-1'), loungeChatFixturePath('c-1', 'ch-2')]) {
      for (const width of WIDTHS) {
        expect(chooseShell({ pathname, enabled: true, width }), pathname).toEqual({ kind: 'classic' });
        expect(chooseShell({ pathname, enabled: true, width, fixtures: true }).kind, pathname).toBe('lounge');
      }
    }
  });

  it('a registered route outside its widths is the old shell', () => {
    const routes: LoungeRoute[] = [{ path: '/community/:communityId', widths: ['phone'], load: fakeLoad }];
    expect(chooseShell({ pathname: '/community/c1', enabled: true, width: 'phone', routes }).kind).toBe('lounge');
    expect(chooseShell({ pathname: '/community/c1', enabled: true, width: 'compact', routes })).toEqual({ kind: 'classic' });
    expect(chooseShell({ pathname: '/community/c1', enabled: true, width: 'wide', routes })).toEqual({ kind: 'classic' });
  });

  it('extracts the params of the matched pattern', () => {
    const routes: LoungeRoute[] = [{ path: '/community/:communityId/channel/:channelId', widths: ['wide'], load: fakeLoad }];
    const choice = chooseShell({ pathname: '/community/c1/channel/ch2', enabled: true, width: 'wide', routes });
    expect(choice).toEqual({ kind: 'lounge', route: routes[0], params: { communityId: 'c1', channelId: 'ch2' } });
  });

  it('matches the whole path only: a community route does not match one of its channels', () => {
    const routes: LoungeRoute[] = [{ path: '/community/:communityId', widths: ['wide'], load: fakeLoad }];
    expect(chooseShell({ pathname: '/community/c1/channel/ch2', enabled: true, width: 'wide', routes })).toEqual({ kind: 'classic' });
    expect(chooseShell({ pathname: '/__lounge/more', enabled: true, fixtures: true, width: 'wide' })).toEqual({ kind: 'classic' });
  });

  it('the first registered match decides, even when it is not converted at this width', () => {
    const first: LoungeRoute = { path: '/a/:id', widths: ['phone'], load: fakeLoad };
    const second: LoungeRoute = { path: '/a/:other', widths: ['wide'], load: fakeLoad };
    expect(chooseShell({ pathname: '/a/1', enabled: true, width: 'wide', routes: [first, second] })).toEqual({ kind: 'classic' });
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

describe('the registry (LOUNGE_ROUTES)', () => {
  const table = appRoutes();

  it('has unique paths, each with at least one width', () => {
    const registered = LOUNGE_ROUTES.map((route) => route.path);
    expect(new Set(registered).size).toBe(registered.length);
    for (const route of LOUNGE_ROUTES) expect(route.widths.length).toBeGreaterThan(0);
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
    for (const path of [
      COMMUNITY_SETTINGS_PATH,
      COMMUNITY_SETTINGS_SECTION_PATH,
      CREATE_COMMUNITY_PATH,
      CHANNEL_SEARCH_PATH,
      COMMUNITIES_PATH,
      NOT_FOUND_PATH,
    ]) {
      expect(LOUNGE_ROUTES.find((route) => route.path === path)?.widths).toEqual(['phone', 'compact', 'wide']);
    }
    for (const path of [INBOX_PATH, MENTIONS_PATH, DM_CONVERSATION_PATH]) {
      expect(LOUNGE_ROUTES.find((route) => route.path === path)?.widths).toEqual(['phone', 'compact', 'wide']);
    }
    for (const path of [
      INSTANCE_ADMIN_PATH,
      INSTANCE_ADMIN_USERS_PATH,
      INSTANCE_ADMIN_COMMUNITIES_PATH,
      INSTANCE_ADMIN_INVITES_PATH,
      INSTANCE_ADMIN_ROLES_PATH,
      INSTANCE_ADMIN_STORAGE_PATH,
      INSTANCE_ADMIN_SETTINGS_PATH,
    ]) {
      expect(LOUNGE_ROUTES.find((route) => route.path === path)?.widths).toEqual(['phone', 'compact', 'wide']);
    }
    expect(LOUNGE_ROUTES.find((route) => route.path === COMMUNITY_HOME_PATH)?.widths).toEqual(['phone', 'compact', 'wide']);
    expect(LOUNGE_ROUTES.find((route) => route.path === CHANNEL_CHAT_PATH)?.widths).toEqual(['phone', 'compact', 'wide']);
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
    expect(chooseShell({ pathname: '/__lounge/settings/notifications', enabled: true, fixtures: true, width: 'phone' })).toMatchObject({
      kind: 'lounge',
      params: { section: 'notifications' },
    });
    // The room path is its own pattern, never the chat fixture's.
    expect(chooseShell({ pathname: '/__lounge/community/c-1/room/vc-1', enabled: true, fixtures: true, width: 'wide' })).toMatchObject({
      kind: 'lounge',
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

  it('the not-found fallback never takes a known old-shell route, a fixture, or a path in Electron', () => {
    for (const width of WIDTHS) {
      for (const pathname of ['/debug/notifications', '/login', '/debug/design']) {
        expect(chooseShell({ pathname, enabled: true, width }), `${pathname} at ${width}`).toEqual({ kind: 'classic' });
      }
      const admin = chooseShell({ pathname: '/admin/users', enabled: true, width });
      expect(admin.kind === 'lounge' && admin.route.path, width).toBe(INSTANCE_ADMIN_USERS_PATH);
      expect(chooseShell({ pathname: '/__lounge/more', enabled: true, fixtures: true, width }), width).toEqual({ kind: 'classic' });
      expect(chooseShell({ pathname: '/no/such/page', enabled: true, width, electron: true }), width).toEqual({ kind: 'classic' });
      const choice = chooseShell({ pathname: '/no/such/page', enabled: true, width });
      expect(choice.kind === 'lounge' && choice.route.path, width).toBe(NOT_FOUND_PATH);
      const communities = chooseShell({ pathname: COMMUNITIES_PATH, enabled: true, width });
      expect(communities.kind === 'lounge' && communities.route.path, width).toBe(COMMUNITIES_PATH);
      expect(chooseShell({ pathname: COMMUNITIES_PATH, enabled: false, width }), width).toEqual({ kind: 'classic' });
    }
  });

  it('only a fixture sets `links`: a real screen links to the app\'s routes', async () => {
    expect(await routesSettingLinksOutsideFixtures(LOUNGE_ROUTES)).toEqual([]);
    // The rule bites: a real route whose descriptor sets links is reported.
    const realWithLinks: LoungeRoute = {
      path: '/community/:communityId',
      widths: ['phone'],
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
    expect(route.widths).toEqual(['phone', 'compact', 'wide']);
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
