/**
 * An old address asked for again while the page it leads to is still loading. The redirect stays mounted until that
 * page is ready (navigation is a transition), so nothing unmounts and mounts it again: it has to notice by itself, or
 * the address stays on `/` over a blank page. On the real hash router: a link or a typed address reaches it as a
 * popstate with no key of its own.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { StrictMode, Suspense, lazy, type ComponentType, type JSX } from 'react';
import { act, render, screen, waitFor } from '@testing-library/react';
import { HashRouter, Route, Routes, useNavigate, type NavigateFunction } from 'react-router-dom';
import { KitProvider } from '../../../kit';
import redirectHome from '../../../shell/lounge/screens/RedirectScreens';
import { CommunityRedirect } from '../../../shell/lounge/screens/CommunityRedirect';
import { forgetRouteMemory } from '../../../shell/routeMemory';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';

vi.mock('../../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'u-me' } }) }));
vi.mock('../../../data/channels', async (importOriginal) => {
  const { createChannel } = await import('../../test-utils');
  const all = [createChannel({ id: 'ch-general', name: 'general', communityId: 'c-1', position: 1 })];
  return { ...(await importOriginal<Record<string, unknown>>()), useCommunityChannels: () => ({ all, status: 'success' }) };
});

let navigate: NavigateFunction;
function Navigator(): null {
  navigate = useNavigate();
  return null;
}

/** A page whose code arrives when the test says so. */
function slowPage(text: string) {
  let arrive!: () => void;
  const Page = lazy(
    () =>
      new Promise<{ default: ComponentType }>((resolve) => {
        arrive = () => resolve({ default: () => <h1>{text}</h1> });
      }),
  );
  return { Page, arrive: () => act(async () => arrive()) };
}

function open(address: string, from: string, redirect: JSX.Element, target: string) {
  window.history.replaceState(null, '', `#${address}`);
  const { Page, arrive } = slowPage('The page');
  const Never = lazy(() => new Promise<{ default: ComponentType }>(() => undefined));
  render(
    <StrictMode>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <HashRouter>
          <Navigator />
          <Suspense fallback={null}>
            <Routes>
              <Route path={from} element={redirect} />
              <Route path={target} element={<Page />} />
              <Route path="/friends" element={<Never />} />
            </Routes>
          </Suspense>
        </HashRouter>
      </KitProvider>
    </StrictMode>,
  );
  return arrive;
}

const hash = () => window.location.hash;

/** What a link, a bookmark or a typed address does; resolves once the router has heard of it. */
async function goToAddress(address: string): Promise<void> {
  await act(async () => {
    const heard = new Promise((resolve) => window.addEventListener('popstate', resolve, { once: true }));
    window.location.hash = address;
    await heard;
  });
}

describe('a redirect asked for again while its target loads', () => {
  beforeEach(() => {
    localStorage.clear();
    forgetRouteMemory();
    mockViewport(WIDTH.wide);
  });
  afterEach(() => window.history.replaceState(null, '', '#/'));

  const cases = [
    { name: 'home', address: '/', from: '/', redirect: <redirectHome.Body params={{}} />, target: '/direct-messages' },
    {
      name: 'a community',
      address: '/community/c-1',
      from: '/community/:id',
      redirect: <CommunityRedirect params={{ communityId: 'c-1' }} />,
      target: '/community/c-1/channel/ch-general',
    },
  ];

  describe.each(cases)('$name', ({ address, from, redirect, target }) => {
    it('by its address', async () => {
      const arrive = open(address, from, redirect, target);
      await waitFor(() => expect(hash()).toBe(`#${target}`));
      await goToAddress(address);
      await waitFor(() => expect(hash()).toBe(`#${target}`));
      await arrive();
      expect(await screen.findByRole('heading', { name: 'The page' })).toBeInTheDocument();
    });

    it('after another page that never got to show', async () => {
      const arrive = open(address, from, redirect, target);
      await waitFor(() => expect(hash()).toBe(`#${target}`));
      await goToAddress('/friends');
      expect(hash()).toBe('#/friends');
      await goToAddress(address);
      await waitFor(() => expect(hash()).toBe(`#${target}`));
      await arrive();
      expect(await screen.findByRole('heading', { name: 'The page' })).toBeInTheDocument();
    });

    it('by the app itself', async () => {
      const arrive = open(address, from, redirect, target);
      await waitFor(() => expect(hash()).toBe(`#${target}`));
      await act(async () => navigate(address));
      await waitFor(() => expect(hash()).toBe(`#${target}`));
      await arrive();
      expect(await screen.findByRole('heading', { name: 'The page' })).toBeInTheDocument();
    });
  });
});
