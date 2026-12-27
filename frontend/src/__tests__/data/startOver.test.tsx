/** Starting over: the way to the provider and back, and a question closed while it runs. */
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { E2eeSourceContext } from '../../data/e2eeDevices';
import { readAttempt, readListProof } from '../../data/oidc';
import { useStartOver } from '../../data/startOver';
import { createFakeE2ee, e2eeSnapshot, type FakeE2ee } from '../../stories/fixtures/e2ee';

const sdk = vi.hoisted(() => ({
  settings: vi.fn(),
  methods: vi.fn(),
  start: vi.fn(),
}));
vi.mock('../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  instanceControllerGetPublicSettings: sdk.settings,
  authMethodsControllerMethods: sdk.methods,
  oidcControllerStartLinked: sdk.start,
}));
const left = vi.hoisted(() => vi.fn());
vi.mock('../../utils/leavePage', () => ({ leavePage: left }));

const answered = (data: object) => Promise.resolve({ data, response: { ok: true, status: 200 } });
const waitingSource = (more: Parameters<typeof createFakeE2ee>[1] = {}) =>
  createFakeE2ee(e2eeSnapshot({ phase: 'waiting', devices: [] }), more);

const hook = (source: FakeE2ee) =>
  renderHook(() => useStartOver(), {
    wrapper: ({ children }: { children: ReactNode }) => (
      <E2eeSourceContext.Provider value={source}>{children}</E2eeSourceContext.Provider>
    ),
  });

beforeEach(() => {
  sessionStorage.clear();
  sdk.settings.mockImplementation(() => answered({ oidc: { startUrl: `${window.location.origin}/start` } }));
  sdk.methods.mockImplementation(() =>
    answered({ hasPassword: true, passwordSignIn: true, provider: { linked: true, buttonText: 'Provider' } }),
  );
  sdk.start.mockImplementation(() => answered({ url: 'https://id.example/go', flow: 'flow-1' }));
  left.mockReset();
});
afterEach(() => sessionStorage.clear());

describe('useStartOver', () => {
  it('goes to the provider remembering that the sign-in is for starting over', async () => {
    const { result } = hook(waitingSource());
    act(() => result.current.open());
    await waitFor(() => expect(result.current.view.step).toBe('prove'));
    act(() => result.current.proveAtProvider());
    await waitFor(() => expect(left).toHaveBeenCalledWith('https://id.example/go'));
    expect(readAttempt('flow-1')).toMatchObject({ purpose: 'confirm', proofFor: 'e2eeList' });
  });

  it('goes on by itself once back from the provider, and sends the proof once', async () => {
    // What the return page keeps after such a sign-in
    sessionStorage.setItem('semaphore:oidc:list-proof', JSON.stringify({ flow: 'flow-1', nonce: 'n' }));
    expect(readListProof()).toEqual({ flow: 'flow-1', nonce: 'n' });
    const source = waitingSource();
    hook(source);
    await waitFor(() =>
      expect(source.taps).toEqual([['startOver', null], ['startOver', { oidcFlow: 'flow-1', proofNonce: 'n' }]]),
    );
    expect(readListProof()).toBeNull();
  });

  it('stays closed when the answer comes after it was closed', async () => {
    const source = waitingSource();
    let answer!: (value: { type: 'refused'; status: number; code: null }) => void;
    const startOver = source.startOver;
    source.startOver = (proof) => (proof === null ? startOver(null) : new Promise((resolve) => (answer = resolve)));
    const { result } = hook(source);
    act(() => result.current.open());
    await waitFor(() => expect(result.current.view.step).toBe('prove'));
    act(() => result.current.prove('wrong'));
    act(() => result.current.close());
    await act(async () => answer({ type: 'refused', status: 403, code: null }));
    expect(result.current.view).toEqual({ step: 'closed' });
  });
});
