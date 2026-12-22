/**
 * The old addresses the new shell replaces (#848 C5): where each leads, and that it replaces its history entry, so
 * Back returns to what came before it. Which shell answers them, per design setting, width and Electron, is
 * chooseShell.test.ts.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { useLayoutEffect, type ComponentType } from 'react';
import { screen, waitFor } from '@testing-library/react';
import { Route, Routes, useLocation, useNavigate } from 'react-router-dom';
import redirectHome, {
  communityEditScreen,
  communityEditTarget,
  ownProfileScreen,
} from '../../../shell/lounge/screens/RedirectScreens';
import type { BareScreen, LoungeScreenProps } from '../../../shell/lounge/screen';
import { forgetRouteMemory, notePathname, previousPathname } from '../../../shell/routeMemory';
import { renderWithProviders } from '../../test-utils';

beforeEach(() => forgetRouteMemory());

function Where() {
  const location = useLocation();
  const navigate = useNavigate();
  // As the frame does: it tells the route memory which Lounge path shows.
  useLayoutEffect(() => notePathname(location.pathname), [location.pathname]);
  return (
    <>
      <output data-testid="where">{location.pathname}</output>
      <button type="button" onClick={() => void navigate(-1)}>
        back
      </button>
    </>
  );
}

function open(pattern: string, entry: string, descriptor: BareScreen) {
  const Body = descriptor.Body as ComponentType<LoungeScreenProps>;
  notePathname('/before');
  return renderWithProviders(
    <>
      <Routes>
        <Route path={pattern} element={<Body params={{ communityId: 'c-1' }} />} />
        <Route path="*" element={null} />
      </Routes>
      <Where />
    </>,
    { routerProps: { initialEntries: ['/before', entry], initialIndex: 1 } },
  );
}

const where = () => screen.getByTestId('where').textContent;

describe('the redirect screens', () => {
  it.each([
    ['/', '/', redirectHome, '/direct-messages'],
    ['/profile', '/profile', ownProfileScreen, '/settings/profile'],
    ['/profile/edit', '/profile/edit', ownProfileScreen, '/settings/profile'],
    ['/community/:communityId/edit', '/community/c-1/edit?tab=members', communityEditScreen, '/community/c-1/settings/members'],
    ['/community/:communityId/edit', '/community/c-1/edit', communityEditScreen, '/community/c-1/settings'],
  ])('%s (%s) replaces itself, so Back skips it', async (pattern, entry, descriptor, target) => {
    const { user } = open(pattern, entry, descriptor);
    await waitFor(() => expect(where()).toBe(target));
    expect(previousPathname()).toBe('/before');
    await user.click(screen.getByRole('button', { name: 'back' }));
    await waitFor(() => expect(where()).toBe('/before'));
    expect(descriptor.useTitle({})).toBeNull();
  });

  it.each([
    ['settings', '/overview'],
    ['overview', '/overview'],
    ['members', '/members'],
    ['channels', '/channels'],
    ['private-channels', '/private-channels'],
    ['roles', '/roles'],
    ['mention-groups', '/mention-groups'],
    ['custom-emoji', '/custom-emoji'],
    ['moderation', '/moderation'],
    ['soundboard', '/soundboard'],
    ['invites', '/invites'],
    ['nonsense', ''],
    ['', ''],
    [null, ''],
  ])('the classic ?tab=%s is the settings path "%s"', (tab, suffix) => {
    expect(communityEditTarget('c-1', tab)).toBe(`/community/c-1/settings${suffix}`);
  });
});
