/**
 * RouteFocus on Back inside the shell (design B6): a history pop to a route whose row was remembered focuses
 * that row (as on entry from outside the shell); a push to it does not. No navigation takes focus out of an open menu.
 */
import { useRef, useState, type JSX } from 'react';
import { beforeEach, describe, expect, it } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, useLocation, useNavigate, type NavigateFunction } from 'react-router-dom';
import { KitProvider, Menu } from '../../kit';
import { RouteFocus } from '../../shell/lounge/frame/RouteFocus';
import { LOUNGE_ROW_ATTRIBUTE, forgetRouteMemory, rememberActivatedRow } from '../../shell/routeMemory';

let go: NavigateFunction = () => undefined;

function Frame(): JSX.Element {
  const root = useRef<HTMLDivElement>(null);
  const { pathname } = useLocation();
  go = useNavigate();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  return (
    <div ref={root}>
      <nav aria-label="Community">
        <a href="#/home/lobby" {...{ [LOUNGE_ROW_ATTRIBUTE]: 'lobby' }}>
          lobby
        </a>
      </nav>
      <main>
        <h1>{pathname}</h1>
        <button type="button">Back</button>
        <button type="button" onClick={(event) => setAnchor(event.currentTarget)}>
          More
        </button>
        <Menu
          open={anchor !== null}
          anchor={anchor}
          onClose={() => setAnchor(null)}
          label="Actions"
          items={[{ id: 'reply', label: 'Reply', onSelect: () => undefined }]}
        />
      </main>
      <div role="dialog" aria-label="Members">
        <button type="button">Close</button>
      </div>
      <RouteFocus rootRef={root} pathname={pathname} title={pathname} />
    </div>
  );
}

function setup() {
  return render(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <MemoryRouter initialEntries={['/home']}>
        <Frame />
      </MemoryRouter>
    </KitProvider>,
  );
}

describe('RouteFocus: Back to a remembered row', () => {
  beforeEach(() => forgetRouteMemory());

  it('a history pop back to the route focuses its remembered row', () => {
    setup();
    rememberActivatedRow('/home', 'lobby');
    act(() => go('/home/lobby'));
    screen.getByRole('button', { name: 'Back' }).focus();
    act(() => go(-1));
    expect(screen.getByRole('link', { name: 'lobby' })).toHaveFocus();
  });

  it('a push to the same route focuses its heading instead', () => {
    setup();
    rememberActivatedRow('/home', 'lobby');
    act(() => go('/home/lobby'));
    screen.getByRole('button', { name: 'Back' }).focus();
    act(() => go('/home'));
    expect(screen.getByRole('heading', { name: '/home' })).toHaveFocus();
  });

  it('never focuses a remembered row behind an open dialog', () => {
    setup();
    rememberActivatedRow('/home', 'lobby');
    act(() => go('/home/lobby'));
    screen.getByRole('button', { name: 'Close' }).focus();
    act(() => go(-1));
    expect(screen.getByRole('button', { name: 'Close' })).toHaveFocus();
  });
});

describe('RouteFocus: a menu open as the path changes (#1668)', () => {
  beforeEach(() => forgetRouteMemory());

  const openMenu = () => {
    const more = screen.getByRole('button', { name: 'More' });
    more.focus();
    fireEvent.click(more);
    expect(screen.getByRole('menuitem', { name: 'Reply' })).toHaveFocus();
  };

  it('a push leaves focus in the menu, and closing it returns focus to its opener', async () => {
    setup();
    openMenu();
    act(() => go('/home/lobby'));
    expect(screen.getByRole('heading', { name: '/home/lobby', hidden: true })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: 'Reply' })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole('menuitem', { name: 'Reply' }), { key: 'Escape' });
    await waitFor(() => expect(screen.getByRole('button', { name: 'More' })).toHaveFocus());
  });

  it('Back does not focus the remembered row behind the menu', () => {
    setup();
    rememberActivatedRow('/home', 'lobby');
    act(() => go('/home/lobby'));
    openMenu();
    act(() => go(-1));
    expect(screen.getByRole('menuitem', { name: 'Reply' })).toHaveFocus();
  });
});
