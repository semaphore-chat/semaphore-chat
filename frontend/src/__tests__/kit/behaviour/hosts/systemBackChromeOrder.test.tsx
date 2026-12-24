/**
 * The system Back (kit/behaviour/hosts/systemBack.ts) in Chrome's listener order. Chrome runs the window's own popstate
 * listeners in the order they were added, capture ones included; jsdom runs capture ones first. So here every popstate
 * listener is added without capture. In a file of its own: a listener added in jsdom's order must not be left over.
 */
import { useState } from 'react';
import { HashRouter, useLocation, useNavigate } from 'react-router-dom';
import { afterAll, afterEach, beforeAll, describe, expect, it, vi, type MockInstance } from 'vitest';
import { act, cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import { Button, Sheet, useSystemBack } from '../../../../kit';
import { SYSTEM_BACK_KEY } from '../../../../kit/behaviour/hosts/systemBack';
import { installFirstPopState } from '../../../../utils/firstPopState';
import { renderWithKit } from '../../../test-utils/renderWithKit';

const marker = (): unknown[] =>
  ((window.history.state as Record<string, unknown> | null)?.[SYSTEM_BACK_KEY] as unknown[] | undefined) ?? [];

/** Waits until history is still: jsdom runs a traversal in a task, and the bridge may start another. */
async function settle(): Promise<void> {
  for (let i = 0; i < 5; i++) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 5));
    });
  }
}

let add: MockInstance;
let remove: MockInstance;
beforeAll(() => {
  const realAdd = window.addEventListener.bind(window);
  const realRemove = window.removeEventListener.bind(window);
  type Args = [type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions];
  add = vi
    .spyOn(window, 'addEventListener')
    .mockImplementation((...[type, listener, options]: Args) => realAdd(type, listener, type === 'popstate' ? false : options));
  remove = vi
    .spyOn(window, 'removeEventListener')
    .mockImplementation((...[type, listener, options]: Args) => realRemove(type, listener, type === 'popstate' ? false : options));
  // As main.tsx, before the first render.
  installFirstPopState();
});
afterEach(async () => {
  cleanup();
  await settle();
});
afterAll(() => {
  add.mockRestore();
  remove.mockRestore();
});

describe('useSystemBack mounted after the router (the Lounge is a lazy chunk)', () => {
  /** Every address the router showed, in order. */
  let shown: string[];

  /** The sheet is open while the address says so (`?thread=`), as the Lounge's thread at compact. */
  function ThreadChat() {
    const location = useLocation();
    const navigate = useNavigate();
    const thread = new URLSearchParams(location.search).has('thread');
    return (
      <Sheet open={thread} title="Thread" onClose={() => navigate('/chat', { replace: true })}>
        <Button onClick={() => navigate('/chat?thread=t1', { replace: true })}>Drop highlight</Button>
      </Sheet>
    );
  }
  function Lounge() {
    useSystemBack(true, useLocation().key);
    return <ThreadChat />;
  }
  function LateApp() {
    const location = useLocation();
    const [loaded, setLoaded] = useState(false);
    const here = `${location.pathname}${location.search}`;
    if (shown[shown.length - 1] !== here) shown.push(here);
    return loaded ? <Lounge /> : <Button onClick={() => setLoaded(true)}>Load</Button>;
  }
  async function openCold(path: string): Promise<void> {
    shown = [];
    window.history.pushState(null, '', `#${path}`);
    renderWithKit(
      <HashRouter>
        <LateApp />
      </HashRouter>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Load' }));
    await settle();
    expect(screen.getByRole('dialog', { name: 'Thread' })).toBeInTheDocument();
    expect(marker()).toHaveLength(1);
  }

  it('a cold ?thread= link: one press of Close closes the sheet, and the router never goes back to the thread', async () => {
    await openCold('/chat?thread=t1');
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    await settle();
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Thread' })).toBeNull());
    expect(shown).toEqual(['/chat?thread=t1', '/chat']);
    expect(window.location.hash).toBe('#/chat');
    expect(marker()).toEqual([]);
  });

  it('a replace under a sheet that stays open (the ?highlight= clean-up of a cold link) is not undone in the router', async () => {
    await openCold('/chat?highlight=m1&thread=t1');
    fireEvent.click(screen.getByRole('button', { name: 'Drop highlight' }));
    await settle();
    expect(shown).toEqual(['/chat?highlight=m1&thread=t1', '/chat?thread=t1']);
    expect(window.location.hash).toBe('#/chat?thread=t1');
    expect(screen.getByRole('dialog', { name: 'Thread' })).toBeInTheDocument();
    expect(marker()).toHaveLength(1);
  });
});
