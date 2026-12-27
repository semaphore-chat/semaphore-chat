/**
 * `/#/link` (shell/lounge/auth/LinkScreen over data/codeSignIn) against a mock server: each step, what is sent,
 * what stops when the screen is left, and that nothing secret reaches storage or the console.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { delay, http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { createTestQueryClient } from '../../test-utils';
import { renderWithKit } from '../../test-utils/renderWithKit';
import { LinkScreen } from '../../../shell/lounge/auth/LinkScreen';
import { LoginScreen } from '../../../shell/lounge/auth/LoginScreen';
import { takeCodeSignInNotice } from '../../../data/codeSignInNotice';
import { POLL_MS } from '../../../data/deviceLink';
import { forgetOpenedLink, installSignInLinkCapture, openedLink } from '../../../utils/signInLink';
import { ANDROID_APP_PACKAGE } from '../../../utils/desktopLogin';
import { NATIVE_APP_RELEASE_PAGE } from '../../../utils/nativeApps';
import {
  clearTokens,
  getAccessToken,
  isServerSignOutOwed,
  refreshSession,
  setAccessToken,
} from '../../../utils/tokenService';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  refreshSession: vi.fn(),
}));
vi.mock('../../../shell/loungeRootChunk', () => ({ loadLoungeRoot: vi.fn(async () => ({})) }));
const leavePage = vi.fn();
vi.mock('../../../utils/leavePage', () => ({ leavePage: (url: string) => leavePage(url) }));
const isAndroid = vi.fn(() => false);
vi.mock('../../../utils/platform', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  isAndroid: () => isAndroid(),
}));
const logout = vi.fn(async () => true);
vi.mock('../../../utils/serverSignOut', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  settleOwedServerSignOut: () => logout(),
}));
const startScanner = vi.fn();
vi.mock('../../../data/codeScanner', () => ({ startScanner: (...args: unknown[]) => startScanner(...args) }));

const SECRET = 'S3cr3t_-'.padEnd(43, 'x');
const CODE = 'c'.repeat(43);
const api = (path: string) => `http://localhost:3000/api${path}`;

let sent: { claim: unknown[]; poll: unknown[]; redeem: unknown[] };
let pollAnswer: () => Response;

const refuse = (status: number, errorCode?: string) => () =>
  HttpResponse.json({ statusCode: status, message: 'refused', errorCode }, { status });

function serve({
  settings = { deviceLinkSignIn: true } as Record<string, unknown>,
  claim,
}: { settings?: Record<string, unknown>; claim?: () => Response } = {}) {
  server.use(
    http.get(api('/instance/settings/public'), () =>
      HttpResponse.json({ name: 'Home', passwordSignIn: true, registrationMode: 'CLOSED', oidc: null, ...settings }),
    ),
    http.post(api('/auth/device-link/claim'), async ({ request }) => {
      sent.claim.push(await request.json());
      return claim?.() ?? HttpResponse.json({ code: CODE, digits: '482913', expiresInSeconds: 120 });
    }),
    http.post(api('/auth/device-link/poll'), async ({ request }) => {
      sent.poll.push(await request.json());
      return pollAnswer();
    }),
    http.post(api('/auth/desktop/token'), async ({ request }) => {
      sent.redeem.push(await request.json());
      return HttpResponse.json({ accessToken: 'token-1' });
    }),
    http.get(api('/users/profile'), () => HttpResponse.json({ username: 'ana', displayName: 'Ana' })),
  );
}

const answer = (status: string) => () => HttpResponse.json({ status });

/** What was logged, with what is inside objects and errors. */
function printed(value: unknown): string {
  const seen = new WeakSet<object>();
  return (
    JSON.stringify(value, (_key, inner: unknown) => {
      if (typeof inner !== 'object' || inner === null) return inner;
      if (seen.has(inner)) return '[seen]';
      seen.add(inner);
      if (inner instanceof Map || inner instanceof Set) return [...inner];
      if (inner instanceof Error) {
        return { ...inner, name: inner.name, message: inner.message, stack: inner.stack, cause: inner.cause };
      }
      return inner;
    }) ?? String(value)
  );
}

function open(entry: string | { pathname: string; state: unknown } = '/link') {
  return renderWithKit(
    <QueryClientProvider client={createTestQueryClient()}>
      <MemoryRouter initialEntries={[entry]}>
        <Routes>
          <Route path="/link" element={<LinkScreen />} />
          <Route path="/login" element={<LoginScreen />} />
          <Route path="/" element={<p>the app</p>} />
          <Route path="/friends" element={<p>friends page</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const tick = (ms = POLL_MS) => act(() => vi.advanceTimersByTimeAsync(ms));
const heading = (name: string) => screen.findByRole('heading', { level: 1, name });

async function type(user: ReturnType<typeof open>['user'], code = 'kxrtwmpb') {
  await user.type(await screen.findByRole('textbox', { name: 'Code' }), code);
  await user.click(screen.getByRole('button', { name: 'Continue' }));
}

function openLink(query: string) {
  window.history.replaceState(null, '', `/#/link?${query}`);
  return installSignInLinkCapture();
}

let stopCapture: (() => void) | undefined;
const consoles: ReturnType<typeof vi.spyOn>[] = [];

beforeEach(() => {
  sent = { claim: [], poll: [], redeem: [] };
  pollAnswer = answer('waiting');
  clearTokens();
  takeCodeSignInNotice();
  localStorage.clear();
  sessionStorage.clear();
  vi.mocked(refreshSession).mockReset().mockResolvedValue({ status: 'rejected' });
  leavePage.mockReset();
  isAndroid.mockReset().mockReturnValue(false);
  logout.mockClear();
  startScanner.mockReset().mockReturnValue(vi.fn());
  vi.useFakeTimers({ shouldAdvanceTime: true });
  for (const name of ['log', 'info', 'warn', 'error', 'debug'] as const) {
    consoles.push(vi.spyOn(console, name));
  }
});

afterEach(() => {
  stopCapture?.();
  stopCapture = undefined;
  forgetOpenedLink();
  window.history.replaceState(null, '', '/');
  // Nothing secret anywhere it would stay.
  const said = consoles.flatMap((spy) => spy.mock.calls.flat()).map(printed).join(' ');
  const stored = JSON.stringify([{ ...localStorage }, { ...sessionStorage }]);
  for (const secret of [SECRET, CODE, 'KXRTWMPB', '482913', '482 913']) {
    expect(said).not.toContain(secret);
    expect(stored).not.toContain(secret);
  }
  consoles.splice(0).forEach((spy) => spy.mockRestore());
  vi.useRealTimers();
});

describe('typing the code', () => {
  it('claims, shows the digits, and signs in once approved', async () => {
    serve();
    const { user } = open({ pathname: '/link', state: { returnTo: '/friends' } });
    await type(user);
    await heading('Now approve on your other device');
    expect(screen.getByText('482 913')).toBeInTheDocument();
    expect(screen.getByText('Time left: 2:00')).toBeInTheDocument();
    expect(sent.claim).toEqual([
      { userCode: 'KXRTWMPB', codeChallenge: expect.stringMatching(/^[\w-]{43}$/), codeChallengeMethod: 'S256' },
    ]);

    await tick();
    expect(sent.poll).toEqual([{ code: CODE, codeVerifier: expect.stringMatching(/^[\w-]{43}$/) }]);
    expect(sent.redeem).toHaveLength(0);

    pollAnswer = answer('approved');
    await tick();
    await screen.findByText('friends page');
    expect(sent.redeem).toEqual([
      { code: CODE, codeVerifier: (sent.poll[0] as { codeVerifier: string }).codeVerifier },
    ]);
    expect(getAccessToken()).toBe('token-1');
    expect(takeCodeSignInNotice()).toEqual({ name: 'Ana (@ana)' });
  });

  it('refuses what is not a code without asking the server', async () => {
    serve();
    const { user } = open();
    await type(user, 'kxrt');
    expect(await screen.findByText("That isn't a Semaphore Chat code.")).toBeInTheDocument();
    expect(sent.claim).toHaveLength(0);
  });

  it.each([
    ['refused', 'The sign-in was refused on your other device.'],
    ['expired', 'This code has expired. Show a new one on your other device.'],
  ])('says when the code was %s, and offers another go', async (status, message) => {
    serve();
    const { user } = open();
    await type(user);
    pollAnswer = answer(status);
    await tick();
    expect(await screen.findByText(message)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(screen.getByRole('textbox', { name: 'Code' })).toHaveValue('');
  });

  it.each([
    [409, 'DEVICE_LINK_USED', "This code was already used. If that wasn't you, don't approve it on your other device."],
    [404, 'DEVICE_LINK_EXPIRED', 'This code has expired. Show a new one on your other device.'],
    [403, 'DEVICE_LINK_OFF', "This server doesn't allow signing in with a code."],
    [429, undefined, 'Too many tries. Wait a few minutes, then try again.'],
    [400, undefined, "Can't reach localhost:3000."],
  ])('says why a claim was refused: %i %s', async (status, code, message) => {
    serve({ claim: refuse(status, code) });
    const { user } = open();
    await type(user);
    const host = window.location.host;
    expect(await screen.findByText(message.replace('localhost:3000', host))).toBeInTheDocument();
    expect(sent.poll).toHaveLength(0);
  });

  it('keeps trying while the server cannot be reached, then carries on', async () => {
    serve();
    const { user } = open();
    await type(user);
    pollAnswer = () => HttpResponse.error();
    await tick();
    expect(await screen.findByText(`Can't reach ${window.location.host}. Trying again.`)).toBeInTheDocument();
    pollAnswer = answer('waiting');
    await tick(4 * POLL_MS);
    expect(screen.queryByText(/Trying again/)).not.toBeInTheDocument();
  });

  it('gives up once the code is over and the server still cannot be reached', async () => {
    serve();
    const { user } = open();
    await type(user);
    pollAnswer = () => HttpResponse.error();
    for (let i = 0; i < 10; i += 1) await tick(30_000);
    expect(await screen.findByText('This code has expired. Show a new one on your other device.')).toBeInTheDocument();
  });

  it('asks nothing while the page is hidden, and at once on return', async () => {
    serve();
    const { user } = open();
    await type(user);
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'hidden' });
    await tick(5 * POLL_MS);
    expect(sent.poll).toHaveLength(0);
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' });
    act(() => void document.dispatchEvent(new Event('visibilitychange')));
    await tick(100);
    expect(sent.poll).toHaveLength(1);
  });

  it.each(['Cancel', 'leaving'])('stops asking after %s', async (how) => {
    serve();
    const { user, unmount } = open();
    await type(user);
    await tick();
    const polls = sent.poll.length;
    if (how === 'Cancel') await user.click(screen.getByRole('button', { name: 'Cancel' }));
    else unmount();
    pollAnswer = answer('approved');
    await tick(5 * POLL_MS);
    expect(sent.poll).toHaveLength(polls);
    expect(sent.redeem).toHaveLength(0);
  });

  it('says when the sign-in did not finish', async () => {
    serve();
    server.use(http.post(api('/auth/desktop/token'), refuse(401)));
    const { user } = open();
    await type(user);
    pollAnswer = answer('approved');
    await tick();
    expect(
      await screen.findByText("The sign-in didn't finish. Show a new code on your other device."),
    ).toBeInTheDocument();
    expect(getAccessToken()).toBeNull();
    consoles.find((spy) => spy.getMockName() === 'error')?.mockClear();
  });
});

describe('a link', () => {
  it('asks first, then claims with its secret', async () => {
    serve();
    stopCapture = openLink(`v=1&s=${SECRET}`);
    const { user } = open();
    await heading(`Sign in to ${window.location.host}?`);
    await tick(5 * POLL_MS);
    expect(sent.claim).toHaveLength(0);
    expect(window.location.hash).toBe('#/link');

    await user.click(screen.getByRole('button', { name: 'Sign in here' }));
    await heading('Now approve on your other device');
    expect(sent.claim).toEqual([expect.objectContaining({ secret: SECRET })]);
  });

  it('offers the typed code for one that is not ours', async () => {
    serve();
    stopCapture = openLink('v=1&s=nope');
    open();
    expect(await screen.findByText("That isn't a Semaphore Chat code.")).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Code' })).toBeInTheDocument();
  });

  it('says to update for a newer version', async () => {
    serve();
    stopCapture = openLink(`v=2&s=${SECRET}`);
    open();
    expect(await screen.findByText('This code needs a newer version of the app.')).toBeInTheDocument();
  });

  it.each(['in memory', 'in the cookie'])('does not replace a session held %s', async (where) => {
    serve();
    if (where === 'in memory') setAccessToken('mine');
    else vi.mocked(refreshSession).mockResolvedValue({ status: 'refreshed', token: 'mine' });
    stopCapture = openLink(`v=1&s=${SECRET}`);
    const { user } = open();
    await heading("You're already signed in");
    await user.click(screen.getByRole('button', { name: 'Open Semaphore Chat' }));
    await screen.findByText('the app');
    expect(sent.claim).toHaveLength(0);
  });
});

describe('what the server offers', () => {
  it.each([
    [{ deviceLinkSignIn: false }, "This server doesn't allow signing in with a code."],
    [{}, 'This server needs an update before you can sign in with a code.'],
  ])('%o', async (settings, message) => {
    serve({ settings });
    open();
    expect(await screen.findByText(message)).toBeInTheDocument();
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
  });

  it('can be asked again when there was no answer', async () => {
    serve();
    server.use(http.get(api('/instance/settings/public'), () => HttpResponse.error(), { once: true }));
    const { user } = open();
    await user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('textbox', { name: 'Code' })).toBeInTheDocument();
  });

  it('puts "Use a code" on the sign-in page only when it is on', async () => {
    serve();
    const { user } = open({ pathname: '/login', state: { returnTo: '/friends' } });
    await user.click(await screen.findByRole('button', { name: 'Use a code' }));
    expect(await screen.findByRole('textbox', { name: 'Code' })).toBeInTheDocument();
  });

  it('leaves "Use a code" off otherwise', async () => {
    serve({ settings: { deviceLinkSignIn: false, registrationMode: 'OPEN' } });
    open('/login');
    await screen.findByRole('button', { name: 'Need an account? Register' });
    expect(screen.queryByRole('button', { name: 'Use a code' })).not.toBeInTheDocument();
  });
});

describe('scanning', () => {
  const scanned = () => startScanner.mock.calls[0][1] as (text: string) => boolean;

  async function openScanner() {
    Object.defineProperty(window, 'isSecureContext', { configurable: true, value: true });
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: vi.fn() } });
    serve();
    const utils = open();
    await utils.user.click(await screen.findByRole('button', { name: 'Scan a code' }));
    await vi.waitFor(() => expect(startScanner).toHaveBeenCalled());
    return utils;
  }

  it('accepts a code of this server and stops the camera', async () => {
    const stop = vi.fn();
    startScanner.mockReturnValue(stop);
    await openScanner();
    let taken: boolean | undefined;
    await act(async () => {
      taken = scanned()(`${window.location.origin}/#/link?v=1&s=${SECRET}`);
    });
    expect(taken).toBe(true);
    await heading('Now approve on your other device');
    expect(stop).toHaveBeenCalled();
    expect(sent.claim).toEqual([expect.objectContaining({ secret: SECRET })]);
  });

  it("explains another server's code and never opens it", async () => {
    await openScanner();
    act(() => void scanned()(`https://evil.example.com/#/link?v=1&s=${SECRET}`));
    expect(
      await screen.findByText(
        'That code is for evil.example.com. Open that address in your browser to sign in there.',
      ),
    ).toBeInTheDocument();
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    expect(sent.claim).toHaveLength(0);
  });

  it.each([
    ['refused', 'Semaphore Chat needs the camera to scan. You can type the code instead.'],
    ['none', 'No camera was found. You can type the code instead.'],
    ['busy', 'Something else is using the camera. You can type the code instead.'],
  ])('says so when the camera is %s, and offers typing', async (status, message) => {
    const { user } = await openScanner();
    act(() => (startScanner.mock.calls[0][2] as (s: string) => void)(status));
    expect(await screen.findByText(message)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Type the code' }));
    expect(screen.getByRole('textbox', { name: 'Code' })).toBeInTheDocument();
  });

  it.each(['Type the code', 'leaving'])('stops the camera on %s', async (how) => {
    const stop = vi.fn();
    startScanner.mockReturnValue(stop);
    const { user, unmount } = await openScanner();
    if (how === 'leaving') unmount();
    else await user.click(screen.getByRole('button', { name: how }));
    expect(stop).toHaveBeenCalled();
  });
});

/** An answer held back until the test lets it go. */
function held(body: Record<string, unknown>) {
  let release = () => {};
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const handler = async () => {
    await gate;
    return HttpResponse.json(body);
  };
  return { handler, release: () => release() };
}

const never = async () => {
  await delay('infinite');
  return HttpResponse.json({});
};

/** An access token naming `username`, as the server signs them. */
const tokenFor = (username: string) => `h.${btoa(JSON.stringify({ sub: 'u-1', username }))}.s`;

async function openLinkAndPress() {
  stopCapture = openLink(`v=1&s=${SECRET}`);
  const utils = open();
  await utils.user.click(await screen.findByRole('button', { name: 'Sign in here' }));
  return utils;
}

async function approve(user: ReturnType<typeof open>['user']) {
  await type(user);
  pollAnswer = answer('approved');
  await tick();
}

describe('a session that must not be replaced', () => {
  it('is looked for again at the press', async () => {
    serve();
    stopCapture = openLink(`v=1&s=${SECRET}`);
    const { user } = open();
    const press = await screen.findByRole('button', { name: 'Sign in here' });
    vi.mocked(refreshSession).mockResolvedValue({ status: 'refreshed', token: 'mine' });
    await user.click(press);
    await heading("You're already signed in");
    expect(sent.claim).toHaveLength(0);
  });

  it('is looked for again before the redeem', async () => {
    serve();
    await openLinkAndPress();
    await heading('Now approve on your other device');
    vi.mocked(refreshSession).mockResolvedValue({ status: 'refreshed', token: 'mine' });
    pollAnswer = answer('approved');
    await tick();
    await heading("You're already signed in");
    expect(sent.redeem).toHaveLength(0);
  });

  it('stops at opening without an answer, and asks again on "Try again"', async () => {
    vi.mocked(refreshSession).mockResolvedValue({ status: 'unavailable' });
    serve();
    stopCapture = openLink(`v=1&s=${SECRET}`);
    const { user } = open();
    expect(await screen.findByText(`Can't reach ${window.location.host}.`)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Sign in here' })).not.toBeInTheDocument();
    vi.mocked(refreshSession).mockResolvedValue({ status: 'rejected' });
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await user.click(await screen.findByRole('button', { name: 'Sign in here' }));
    await heading('Now approve on your other device');
  });

  it('claims nothing without an answer at the press, and claims the same code on "Try again"', async () => {
    serve();
    stopCapture = openLink(`v=1&s=${SECRET}`);
    const { user } = open();
    const press = await screen.findByRole('button', { name: 'Sign in here' });
    vi.mocked(refreshSession).mockResolvedValue({ status: 'unavailable' });
    await user.click(press);
    expect(await screen.findByText(`Can't reach ${window.location.host}.`)).toBeInTheDocument();
    expect(sent.claim).toHaveLength(0);
    vi.mocked(refreshSession).mockResolvedValue({ status: 'rejected' });
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await heading('Now approve on your other device');
    expect(sent.claim).toEqual([expect.objectContaining({ secret: SECRET })]);
  });

  it('redeems nothing without an answer, and finishes on "Try again"', async () => {
    serve();
    await openLinkAndPress();
    await heading('Now approve on your other device');
    vi.mocked(refreshSession).mockResolvedValue({ status: 'unavailable' });
    pollAnswer = answer('approved');
    await tick();
    expect(await screen.findByText(`Can't reach ${window.location.host}.`)).toBeInTheDocument();
    expect(sent.redeem).toHaveLength(0);
    vi.mocked(refreshSession).mockResolvedValue({ status: 'rejected' });
    await userEventClick('Try again');
    await screen.findByText('the app');
    expect(sent.redeem).toHaveLength(1);
  });
});

async function userEventClick(name: string) {
  await act(async () => screen.getByRole('button', { name }).click());
}

describe('the claim', () => {
  it('carries the SHA-256 of the verifier that the poll proves', async () => {
    serve();
    const { user } = open();
    await type(user);
    await tick();
    const { codeVerifier } = sent.poll[0] as { codeVerifier: string };
    const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(codeVerifier));
    const expected = btoa(String.fromCharCode(...new Uint8Array(digest)))
      .replace(/\+/g, '-')
      .replace(/\//g, '_')
      .replace(/=+$/, '');
    expect((sent.claim[0] as { codeChallenge: string }).codeChallenge).toBe(expected);
  });
});

describe('an answer that comes too late', () => {
  it('to the claim changes nothing', async () => {
    serve();
    const late = held({ code: CODE, digits: '482913', expiresInSeconds: 120 });
    server.use(http.post(api('/auth/device-link/claim'), late.handler));
    const { user } = open();
    await type(user);
    await user.click(await screen.findByRole('button', { name: 'Cancel' }));
    late.release();
    await tick(100);
    expect(screen.getByRole('textbox', { name: 'Code' })).toBeInTheDocument();
  });

  it('to the poll redeems nothing, even with a new attempt waiting', async () => {
    serve();
    const late = held({ status: 'approved' });
    server.use(http.post(api('/auth/device-link/poll'), late.handler, { once: true }));
    const { user } = open();
    await type(user);
    await tick();
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await type(user);
    await heading('Now approve on your other device');
    late.release();
    await tick(100);
    expect(screen.getByRole('heading', { level: 1, name: 'Now approve on your other device' })).toBeInTheDocument();
    expect(sent.redeem).toHaveLength(0);
  });
});

describe('the link kept from the address bar', () => {
  it('is forgotten at the press', async () => {
    serve();
    await openLinkAndPress();
    expect(openedLink()).toBeNull();
  });

  it('is forgotten for someone signed in', async () => {
    serve();
    setAccessToken('mine');
    stopCapture = openLink(`v=1&s=${SECRET}`);
    open();
    await heading("You're already signed in");
    expect(openedLink()).toBeNull();
  });

  it('is forgotten on leaving the question, so "Use a code" asks for typing', async () => {
    serve();
    stopCapture = openLink(`v=1&s=${SECRET}`);
    const first = open();
    await screen.findByRole('button', { name: 'Sign in here' });
    first.unmount();
    const { user } = open('/login');
    await user.click(await screen.findByRole('button', { name: 'Use a code' }));
    expect(await screen.findByRole('textbox', { name: 'Code' })).toBeInTheDocument();
  });

  it('stays through the double mount of development', async () => {
    serve();
    stopCapture = openLink(`v=1&s=${SECRET}`);
    renderWithKit(
      <QueryClientProvider client={createTestQueryClient()}>
        <MemoryRouter initialEntries={['/link']}>
          <LinkScreen />
        </MemoryRouter>
      </QueryClientProvider>,
      { reactStrictMode: true },
    );
    await screen.findByRole('button', { name: 'Sign in here' });
    await tick(100);
    expect(openedLink()).not.toBeNull();
  });

  it('says whose account the press signs in to', async () => {
    serve();
    stopCapture = openLink(`v=1&s=${SECRET}`);
    open();
    expect(
      await screen.findByText('This signs you in to the account of whoever made the code.'),
    ).toBeInTheDocument();
  });

  it('opens the app by its package only', async () => {
    isAndroid.mockReturnValue(true);
    serve();
    stopCapture = openLink(`v=1&s=${SECRET}`);
    const { user } = open();
    await user.click(await screen.findByRole('button', { name: 'Open in the app' }));
    const origin = encodeURIComponent(window.location.origin);
    expect(leavePage).toHaveBeenCalledWith(
      `intent://link?server=${origin}&v=1&s=${SECRET}#Intent;scheme=${ANDROID_APP_PACKAGE};` +
        `package=${ANDROID_APP_PACKAGE};S.browser_fallback_url=${encodeURIComponent(NATIVE_APP_RELEASE_PAGE)};end`,
    );
  });
});

describe('after the approval', () => {
  it('names the username with the display name', async () => {
    serve();
    server.use(
      http.get(api('/users/profile'), () => HttpResponse.json({ username: 'mallory', displayName: 'Mike' })),
    );
    const { user } = open();
    await approve(user);
    await screen.findByText('the app');
    expect(takeCodeSignInNotice()).toEqual({ name: 'Mike (@mallory)' });
  });

  it.each([
    ['fails', () => HttpResponse.error()],
    ['never answers', never],
  ])('signs in and takes the name from the token when the profile %s', async (_how, profile) => {
    serve();
    server.use(
      http.post(api('/auth/desktop/token'), () => HttpResponse.json({ accessToken: tokenFor('mallory') })),
      http.get(api('/users/profile'), profile),
    );
    const { user } = open();
    await approve(user);
    await tick(6_000);
    expect(screen.getByText('the app')).toBeInTheDocument();
    expect(takeCodeSignInNotice()).toEqual({ name: 'mallory' });
  });

  it('leaves the name for the shell to find when the token has none', async () => {
    serve();
    server.use(http.get(api('/users/profile'), () => HttpResponse.error()));
    const { user } = open();
    await approve(user);
    await screen.findByText('the app');
    expect(takeCodeSignInNotice()).toEqual({ name: null });
  });

  it('ends with a button when the redeem never answers', async () => {
    serve();
    server.use(http.post(api('/auth/desktop/token'), never));
    const { user } = open();
    await approve(user);
    await tick(31_000);
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    consoles.find((spy) => spy.getMockName() === 'error')?.mockClear();
  });

  it('signs out again when the screen is left during the redeem', async () => {
    serve();
    const late = held({ accessToken: 'token-1' });
    server.use(http.post(api('/auth/desktop/token'), late.handler));
    const { user, unmount } = open();
    await approve(user);
    unmount();
    late.release();
    await tick(100);
    expect(logout).toHaveBeenCalledTimes(1);
    expect(isServerSignOutOwed()).toBe(true);
    expect(getAccessToken()).toBeNull();
  });

  it('signs out at once when the screen is left while the account is looked up', async () => {
    serve();
    server.use(http.get(api('/users/profile'), never));
    const { user, unmount } = open();
    await approve(user);
    await tick(100);
    unmount();
    expect(logout).toHaveBeenCalledTimes(1);
    expect(isServerSignOutOwed()).toBe(true);
    await tick(6_000);
    expect(getAccessToken()).toBeNull();
    expect(takeCodeSignInNotice()).toBeNull();
  });
});
