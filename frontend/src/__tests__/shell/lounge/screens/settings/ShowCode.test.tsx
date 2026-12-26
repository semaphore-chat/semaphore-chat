/**
 * Settings > Sessions > "Sign in on your phone" (shell/lounge/screens/settings/ShowCode.tsx over data/deviceLink):
 * proving it's you, the code, the phone that read it, approving and taking back, and what the dialog says when the
 * outcome is unknown.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../../../../msw/server';
import { renderWithProviders } from '../../../../test-utils';
import { KitProvider } from '../../../../../kit';
import { SessionsSection } from '../../../../../shell/lounge/screens/settings/SessionsSection';
import { localHost } from '../../../../../data/deviceLink';
import { logger } from '../../../../../utils/logger';

vi.mock('../../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
const leavePage = vi.hoisted(() => vi.fn());
vi.mock('../../../../../utils/leavePage', () => ({ leavePage }));
const copyToClipboard = vi.hoisted(() => vi.fn());
vi.mock('../../../../../utils/clipboard', () => ({ copyToClipboard }));
// What the code holds is only drawn, never in the page: the test reads it from the piece.
const drawn = vi.hoisted(() => ({ text: null as string | null, real: false }));
vi.mock('../../../../../kit/display/QrCode', async (importOriginal) => {
  const { QrCode: Real } = await importOriginal<typeof import('../../../../../kit/display/QrCode')>();
  return {
    QrCode: ({ text, label }: { text: string; label: string }) => {
      drawn.text = text;
      return drawn.real ? <Real text={text} label={label} /> : <div role="img" aria-label={label} />;
    },
  };
});

const BASE = 'http://localhost:3000/api';
const SECRET = 's'.repeat(43);
const PASSWORD = 'hunter22';

type Status = 'waiting' | 'scanned' | 'approved' | 'done';

/** What the fake server says, and what it was asked. */
let status: Status | { status: number; errorCode?: string };
let client: string;
let calls: string[];
let bodies: Record<string, unknown>[];

const refusal = (code: number, errorCode?: string) =>
  HttpResponse.json({ statusCode: code, ...(errorCode ? { errorCode } : {}) }, { status: code });

interface Server {
  flag?: boolean;
  oidc?: boolean;
  hasPassword?: boolean;
  passwordSignIn?: boolean;
  linked?: boolean;
  serverUrl?: string;
}

function use({ flag = true, oidc = false, hasPassword = true, passwordSignIn = true, linked = false, serverUrl = 'https://chat.example.com' }: Server = {}) {
  server.use(
    http.get(`${BASE}/auth/sessions`, () =>
      HttpResponse.json([{ id: 's1', deviceName: 'Firefox', isCurrent: true, lastUsedAt: new Date().toISOString(), ipAddress: null }]),
    ),
    http.get(`${BASE}/instance/settings/public`, () =>
      HttpResponse.json({
        name: 'S',
        passwordSignIn,
        ...(flag ? { deviceLinkSignIn: true } : {}),
        oidc: oidc ? { buttonText: 'Sign in with Authentik', autoLaunch: false, startUrl: `${window.location.origin}/#/login` } : null,
      }),
    ),
    http.get(`${BASE}/auth/methods`, () =>
      HttpResponse.json({
        hasPassword,
        passwordSignIn,
        provider: oidc ? { buttonText: 'Sign in with Authentik', linked, label: null } : null,
      }),
    ),
    http.post(`${BASE}/auth/device-link`, async ({ request }) => {
      calls.push('start');
      bodies.push((await request.json()) as Record<string, unknown>);
      return HttpResponse.json({ id: 'link-1', secret: SECRET, userCode: 'KXRTWMPB', serverUrl, expiresInSeconds: 300 });
    }),
    http.get(`${BASE}/auth/device-link/:id`, () => {
      calls.push('status');
      if (typeof status !== 'string') return refusal(status.status, status.errorCode);
      const claimed = status !== 'waiting';
      return HttpResponse.json({
        status,
        device: claimed ? { name: 'Pixel 8', clientType: client } : null,
        digits: claimed ? '482913' : null,
        expiresInSeconds: 120,
      });
    }),
    http.post(`${BASE}/auth/device-link/:id/approve`, () => {
      calls.push('approve');
      return new HttpResponse(null, { status: 204 });
    }),
    http.delete(`${BASE}/auth/device-link/:id`, () => {
      calls.push('refuse');
      return new HttpResponse(null, { status: 204 });
    }),
  );
}

const answerOn = (method: 'post' | 'delete', path: string, response: () => Response) =>
  server.use(http[method](`${BASE}${path}`, () => response()));

const render = () =>
  renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <SessionsSection />
    </KitProvider>,
  );

beforeEach(() => {
  status = 'waiting';
  client = 'mobile-native';
  calls = [];
  bodies = [];
  drawn.text = null;
  drawn.real = false;
  leavePage.mockReset();
  copyToClipboard.mockReset();
  sessionStorage.clear();
  vi.useFakeTimers({ shouldAdvanceTime: true });
  use();
});

afterEach(() => {
  vi.useRealTimers();
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' });
});

const tick = (ms = 2000) => act(async () => vi.advanceTimersByTimeAsync(ms));
const dialog = () => screen.getByRole('dialog');
const button = (name: string) => within(dialog()).getByRole('button', { name });
const title = (name: string) => screen.findByRole('dialog', { name });
const count = (call: string) => calls.filter((made) => made === call).length;

async function openProve() {
  const rendered = render();
  await rendered.user.click(await screen.findByRole('button', { name: 'Show code' }));
  await screen.findByText('Enter your password to show the code.');
  return rendered;
}

async function sendPassword(rendered: ReturnType<typeof render>) {
  await rendered.user.type(within(dialog()).getByLabelText('Password', { selector: 'input' }), PASSWORD);
  await rendered.user.click(button('Show code'));
}

async function openCode() {
  const rendered = await openProve();
  await sendPassword(rendered);
  await title('Scan this with your phone');
  return rendered;
}

async function openScanned() {
  const rendered = await openCode();
  status = 'scanned';
  await tick();
  await title('Sign in this phone?');
  return rendered;
}

async function openScanned1s() {
  const rendered = await openScanned();
  await tick(1000);
  return rendered;
}

async function openApproved() {
  const rendered = await openScanned1s();
  await rendered.user.click(button('Sign in this phone'));
  await waitFor(() => expect(count('approve')).toBe(1));
  return rendered;
}

describe('the row', () => {
  it('is not there on a server that does not offer the codes', async () => {
    use({ flag: false });
    const { queryClient } = render();
    await screen.findByText('Firefox');
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.queryByText('Sign in on your phone')).toBeNull();
  });
});

describe('proving it is you', () => {
  it('starts in the password field', async () => {
    await openProve();
    await waitFor(() => expect(within(dialog()).getByLabelText('Password', { selector: 'input' })).toHaveFocus());
  });

  it('sends the password and shows the code, the server and the letters', async () => {
    await openCode();
    expect(bodies).toEqual([{ password: PASSWORD }]);
    expect(drawn.text).toBe(`https://chat.example.com/#/link?v=1&s=${SECRET}`);
    expect(within(dialog()).getByText('chat.example.com')).toBeInTheDocument();
    expect(within(dialog()).getByText('KXRT-WMPB')).toBeInTheDocument();
    expect(within(dialog()).getByRole('img', { name: 'Code for your phone. You can type KXRT-WMPB instead.' })).toBeInTheDocument();
  });

  it.each([
    [403, undefined, 'Wrong password'],
    [429, undefined, 'Too many tries. Wait a few minutes, then try again.'],
    [500, undefined, "Couldn't reach the server. Try again."],
  ])('says why the server refused (%i %s)', async (code, errorCode, words) => {
    answerOn('post', '/auth/device-link', () => refusal(code, errorCode));
    const rendered = await openProve();
    await sendPassword(rendered);
    expect(await within(dialog()).findByText(words)).toBeInTheDocument();
    expect(button('Show code')).toBeEnabled();
  });

  it('points at no button that is not there when password sign-in was just turned off', async () => {
    answerOn('post', '/auth/device-link', () => refusal(403, 'PASSWORD_SIGN_IN_OFF'));
    const rendered = await openProve();
    await sendPassword(rendered);
    expect(await within(dialog()).findByText(/^Password sign-in is turned off and this account isn't connected/, { selector: 'p' })).toBeInTheDocument();
    expect(within(dialog()).queryByText(/Use the other sign-in button/)).toBeNull();
  });

  it('offers the other sign-in button alone when the account has one', async () => {
    use({ oidc: true, linked: true });
    answerOn('post', '/auth/device-link', () => refusal(403, 'PASSWORD_SIGN_IN_OFF'));
    const rendered = await openProve();
    await sendPassword(rendered);
    expect(await within(dialog()).findByText(/Use the other sign-in button/)).toBeInTheDocument();
    expect(button('Sign in with Authentik')).toBeEnabled();
    expect(within(dialog()).queryByLabelText('Password', { selector: 'input' })).toBeNull();
  });

  it('puts focus back in the password field after a wrong password', async () => {
    answerOn('post', '/auth/device-link', () => refusal(403));
    const rendered = await openProve();
    await sendPassword(rendered);
    await within(dialog()).findByText('Wrong password');
    await waitFor(() => expect(within(dialog()).getByLabelText('Password', { selector: 'input' })).toHaveFocus());
  });

  it('says when it was just turned off', async () => {
    answerOn('post', '/auth/device-link', () => refusal(403, 'DEVICE_LINK_OFF'));
    const rendered = await openProve();
    await sendPassword(rendered);
    expect(await screen.findByText('Signing in with a code was just turned off on this server.')).toBeInTheDocument();
  });

  it('offers to try again when the server cannot be asked', async () => {
    server.use(http.get(`${BASE}/auth/methods`, () => refusal(500), { once: true }));
    const { user } = render();
    await user.click(await screen.findByRole('button', { name: 'Show code' }));
    expect(await screen.findByText("Couldn't reach the server. Try again.")).toBeInTheDocument();
    await user.click(button('Show code'));
    expect(await screen.findByText('Enter your password to show the code.')).toBeInTheDocument();
  });

  it.each([
    [true, 'This account has no password and isn\'t connected to a sign-in provider. Ask an administrator to set a password.'],
    [false, "Password sign-in is turned off and this account isn't connected to a sign-in provider. Sign out, then sign in through the provider to connect it."],
  ])('says when there is no way to prove it (password sign-in %s)', async (passwordSignIn, words) => {
    use({ hasPassword: false, passwordSignIn });
    const { user } = render();
    await user.click(await screen.findByRole('button', { name: 'Show code' }));
    expect(await screen.findByText(words)).toBeInTheDocument();
    expect(count('start')).toBe(0);
  });

  it('shows no code for an address only this computer reaches, and leaves none open', async () => {
    use({ serverUrl: 'http://localhost:3000' });
    const rendered = await openProve();
    await sendPassword(rendered);
    await title("Your phone can't reach this address");
    expect(within(dialog()).getByText(/You opened Semaphore Chat at localhost\./)).toBeInTheDocument();
    expect(drawn.text).toBeNull();
    await waitFor(() => expect(count('refuse')).toBe(1));
  });

  it('knows which hosts only this computer reaches', () => {
    for (const url of ['http://localhost', 'http://a.localhost.:5173', 'http://127.0.0.2', 'http://0.0.0.0:80', 'http://[::1]:3000']) {
      expect(localHost(url), url).not.toBeNull();
    }
    for (const url of ['https://chat.example.com', 'http://192.168.1.4', 'http://notlocalhost', 'nonsense']) {
      expect(localHost(url), url).toBeNull();
    }
  });
});

describe('at the provider', () => {
  const startLinked = () =>
    server.use(
      http.post(`${BASE}/auth/oidc/start-linked`, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return HttpResponse.json({ url: 'https://auth.example.com/go', flow: 'F'.repeat(43) });
      }),
    );

  it('goes there for a code, and remembers what for', async () => {
    use({ oidc: true, linked: true, hasPassword: false });
    startLinked();
    const { user } = render();
    await user.click(await screen.findByRole('button', { name: 'Show code' }));
    expect(await screen.findByText('Sign in with your provider again to show the code.')).toBeInTheDocument();
    expect(within(dialog()).queryByRole('button', { name: 'Show code' })).toBeNull();
    await user.click(button('Sign in with Authentik'));
    await waitFor(() => expect(leavePage).toHaveBeenCalledWith('https://auth.example.com/go'));
    const nonce = bodies[0].codeChallenge as string;
    expect(nonce).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(bodies[0]).toEqual({ purpose: 'confirm', confirmFor: 'makeCode', codeChallenge: nonce });
    expect(JSON.parse(sessionStorage.getItem(`semaphore:oidc:attempt:${'F'.repeat(43)}`)!)).toEqual({
      purpose: 'confirm',
      returnTo: '/settings/sessions',
      codeNonce: nonce,
    });
  });

  it('back from there, makes the code with the proof, once', async () => {
    use({ oidc: true, linked: true });
    sessionStorage.setItem('semaphore:oidc:code-proof', JSON.stringify({ flow: 'flow-1', nonce: 'nonce-1' }));
    render();
    await tick(10);
    await title('Scan this with your phone');
    expect(bodies).toEqual([{ oidcFlow: 'flow-1', proofNonce: 'nonce-1' }]);
    expect(sessionStorage.getItem('semaphore:oidc:code-proof')).toBeNull();
  });

  it('keeps the proof for another try when the server could not be asked first', async () => {
    use({ oidc: true, linked: true });
    server.use(http.get(`${BASE}/auth/methods`, () => refusal(500), { once: true }));
    sessionStorage.setItem('semaphore:oidc:code-proof', JSON.stringify({ flow: 'flow-1', nonce: 'nonce-1' }));
    const { user } = render();
    await tick(10);
    await screen.findByText("Couldn't reach the server. Try again.");
    await user.click(button('Show code'));
    await title('Scan this with your phone');
    expect(bodies).toEqual([{ oidcFlow: 'flow-1', proofNonce: 'nonce-1' }]);
    expect(sessionStorage.getItem('semaphore:oidc:code-proof')).toBeNull();
  });

  it('drops an unsent proof when the person gives up', async () => {
    use({ oidc: true, linked: true });
    server.use(http.get(`${BASE}/auth/methods`, () => refusal(500), { once: true }));
    sessionStorage.setItem('semaphore:oidc:code-proof', JSON.stringify({ flow: 'flow-1', nonce: 'nonce-1' }));
    const { user } = render();
    await tick(10);
    await screen.findByText("Couldn't reach the server. Try again.");
    await user.click(button('Cancel'));
    expect(sessionStorage.getItem('semaphore:oidc:code-proof')).toBeNull();
    expect(bodies).toEqual([]);
  });

  it('asks again when the proof ran out', async () => {
    use({ oidc: true, linked: true });
    answerOn('post', '/auth/device-link', () => refusal(403, 'OIDC_FLOW_EXPIRED'));
    sessionStorage.setItem('semaphore:oidc:code-proof', JSON.stringify({ flow: 'flow-1', nonce: 'nonce-1' }));
    render();
    await tick(10);
    expect(await screen.findByText('That sign-in took too long or was already used. Start again.')).toBeInTheDocument();
    expect(button('Sign in with Authentik')).toBeEnabled();
  });
});

describe('the code', () => {
  it('keeps the letters usable while the drawing could not be loaded', async () => {
    drawn.real = true;
    vi.doMock('qr', () => {
      throw new Error('Failed to fetch dynamically imported module');
    });
    const { user } = await openCode();
    expect(await within(dialog()).findByText('Couldn’t load the code.')).toBeInTheDocument();
    expect(button('Try again')).toBeInTheDocument();
    expect(within(dialog()).getByText('chat.example.com')).toBeInTheDocument();
    expect(within(dialog()).getByText('KXRT-WMPB')).toBeInTheDocument();
    await user.click(button('Copy code'));
    expect(copyToClipboard).toHaveBeenCalledWith('KXRT-WMPB');
    status = 'scanned';
    await tick();
    await title('Sign in this phone?');
    vi.doUnmock('qr');
  });

  it('copies the letters', async () => {
    const { user } = await openCode();
    await user.click(button('Copy code'));
    expect(copyToClipboard).toHaveBeenCalledWith('KXRT-WMPB');
  });

  it('Cancel and Escape close it on the server', async () => {
    const { user } = await openCode();
    await user.click(button('Cancel'));
    await waitFor(() => expect(count('refuse')).toBe(1));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await user.click(screen.getByRole('button', { name: 'Show code' }));
    await screen.findByText('Enter your password to show the code.');
    await sendPassword({ user } as never);
    await title('Scan this with your phone');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(count('refuse')).toBe(2));
  });

  it('leaving the screen closes it on the server', async () => {
    const { unmount } = await openCode();
    unmount();
    await waitFor(() => expect(count('refuse')).toBe(1));
  });

  it('closes a code that was made after the dialog was closed', async () => {
    let answer: () => void = () => {};
    const held = new Promise<void>((resolve) => (answer = resolve));
    server.use(
      http.post(`${BASE}/auth/device-link`, async () => {
        await held;
        return HttpResponse.json({ id: 'late', secret: SECRET, userCode: 'KXRTWMPB', serverUrl: null, expiresInSeconds: 300 });
      }),
    );
    const rendered = await openProve();
    await sendPassword(rendered);
    await rendered.user.click(button('Cancel'));
    await act(async () => answer());
    await waitFor(() => expect(count('refuse')).toBe(1));
    expect(drawn.text).toBeNull();
  });

  it('asks only while the page is looked at, and at once on return', async () => {
    await openCode();
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'hidden' });
    await tick(20_000);
    expect(count('status')).toBe(0);
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' });
    act(() => void document.dispatchEvent(new Event('visibilitychange')));
    await waitFor(() => expect(count('status')).toBe(1));
  });

  it('says it is trying again while the server cannot be reached, and waits longer each time', async () => {
    await openCode();
    status = { status: 502 };
    await tick();
    expect(await within(dialog()).findByText("Couldn't reach the server. Trying again.")).toBeInTheDocument();
    await tick(2000);
    expect(count('status')).toBe(1);
    status = 'waiting';
    await tick(2000);
    await waitFor(() => expect(screen.queryByText("Couldn't reach the server. Trying again.")).toBeNull());
  });

  it('expires, and offers a new one that asks who you are again', async () => {
    const { user } = await openCode();
    status = { status: 404, errorCode: 'DEVICE_LINK_EXPIRED' };
    await tick();
    await title('This code has expired');
    expect(within(dialog()).getByText('Codes only work for a few minutes, and a new code replaces the old one.')).toBeInTheDocument();
    await user.click(button('Show a new code'));
    expect(await screen.findByText('Enter your password to show the code.')).toBeInTheDocument();
  });

  it.each([
    ['fails', () => refusal(500)],
    ['never answers', () => new Promise<Response>(() => {})],
  ])('leaves the screen on time when the server %s', async (_, answer) => {
    server.use(
      http.get(`${BASE}/auth/device-link/:id`, answer),
      // Not a multiple of the longest wait between tries.
      http.post(`${BASE}/auth/device-link`, () =>
        HttpResponse.json({ id: 'link-1', secret: SECRET, userCode: 'KXRTWMPB', serverUrl: 'https://chat.example.com', expiresInSeconds: 310 }),
      ),
    );
    await openCode();
    await tick(306_000);
    expect(screen.queryByRole('dialog', { name: 'This code has expired' })).toBeNull();
    await tick(8_000);
    await title('This code has expired');
  });

  it('treats a 404 that is not about the code as the server not being reached', async () => {
    await openCode();
    status = { status: 404 };
    await tick();
    expect(await within(dialog()).findByText("Couldn't reach the server. Trying again.")).toBeInTheDocument();
  });
});

describe('the phone that read it', () => {
  it.each([
    ['mobile-native', 'phone', "Only approve a phone you're holding."],
    ['desktop-native', 'computer', "Only approve a computer that's in front of you."],
    ['web', 'browser', "Only approve a browser that's in front of you."],
  ])('is called what it is (%s)', async (clientType, noun, warning) => {
    client = clientType;
    await openCode();
    status = 'scanned';
    await tick();
    await title(`Sign in this ${noun}?`);
    expect(within(dialog()).getByText('Pixel 8 wants to sign in as you.')).toBeInTheDocument();
    expect(within(dialog()).getByText('482 913')).toBeInTheDocument();
    expect(within(dialog()).getByText(`Your ${noun} should show the same number.`)).toBeInTheDocument();
    expect(within(dialog()).getByText(new RegExp(warning))).toBeInTheDocument();
  });

  it('puts focus on refusing, even from Copy code, so a stray Enter refuses', async () => {
    const { user } = await openCode();
    button('Copy code').focus();
    status = 'scanned';
    await tick();
    await title('Sign in this phone?');
    await waitFor(() => expect(button("Don't sign in")).toHaveFocus());
    await user.keyboard('{Enter}');
    await waitFor(() => expect(count('refuse')).toBe(1));
    expect(count('approve')).toBe(0);
  });

  it('keeps the dialog on a press beside it', async () => {
    const { user } = await openScanned();
    await user.click(dialog().parentElement as HTMLElement);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(count('refuse')).toBe(0);
  });

  it('takes no press on approve in its first second, and stays focusable', async () => {
    const { user } = await openScanned();
    const approve = button('Sign in this phone');
    expect(approve).toHaveAttribute('aria-disabled', 'true');
    expect(approve).not.toBeDisabled();
    await user.click(approve);
    approve.focus();
    await user.keyboard('{Enter}');
    await user.keyboard(' ');
    await tick(100);
    expect(count('approve')).toBe(0);
    await tick(1000);
    expect(approve).not.toHaveAttribute('aria-disabled');
    await user.click(approve);
    await waitFor(() => expect(count('approve')).toBe(1));
  });

  it('starts that second when the page is looked at again', async () => {
    await openCode();
    status = 'scanned';
    server.use(
      http.get(`${BASE}/auth/device-link/:id`, () => {
        Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'hidden' });
        return HttpResponse.json({ status: 'scanned', device: { name: 'Pixel 8', clientType: 'mobile-native' }, digits: '482913', expiresInSeconds: 120 });
      }),
    );
    await tick();
    await title('Sign in this phone?');
    await tick(5000);
    expect(button('Sign in this phone')).toHaveAttribute('aria-disabled', 'true');
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' });
    act(() => void document.dispatchEvent(new Event('visibilitychange')));
    await tick(1100);
    expect(button('Sign in this phone')).not.toHaveAttribute('aria-disabled');
  });

  it('is read out with its number, digit by digit', async () => {
    await openScanned();
    await waitFor(() =>
      expect(document.body.textContent).toContain(
        'Sign in this phone? Pixel 8 wants to sign in as you. Your phone should show the same number. 4 8 2 9 1 3',
      ),
    );
  });

  it('offers no approving without a number to compare, until one comes', async () => {
    let digits: string | null = null;
    server.use(
      http.get(`${BASE}/auth/device-link/:id`, () =>
        HttpResponse.json({ status: 'scanned', device: { name: 'Pixel 8', clientType: 'mobile-native' }, digits, expiresInSeconds: 120 }),
      ),
    );
    await openCode();
    await tick();
    await title('Sign in this phone?');
    expect(within(dialog()).queryByRole('button', { name: 'Sign in this phone' })).toBeNull();
    expect(within(dialog()).queryByText(/should show the same number/)).toBeNull();
    expect(button("Don't sign in")).toBeEnabled();
    digits = '482913';
    await tick();
    expect(await within(dialog()).findByText('482 913')).toBeInTheDocument();
    expect(button('Sign in this phone')).toHaveAttribute('aria-disabled', 'true');
  });

  it('is signed in after approving, and the list is read again', async () => {
    const { user } = await openApproved();
    status = 'done';
    await tick();
    await title('Your phone is signed in');
    expect(within(dialog()).getByText('Pixel 8 is now in your list of devices. You can sign it out there.')).toBeInTheDocument();
    await user.click(button('Done'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(count('refuse')).toBe(0);
  });
});

describe('after the approve button', () => {
  it('can take the approval back', async () => {
    const { user } = await openApproved();
    await user.click(button("Don't sign in"));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(count('refuse')).toBe(1);
  });

  it('says the phone is in when it was too late to take back', async () => {
    const { user } = await openApproved();
    answerOn('delete', '/auth/device-link/:id', () => refusal(409));
    await user.click(button("Don't sign in"));
    await title('Your phone is signed in');
  });

  it.each([404, 500])('says it cannot tell when the code is gone or the server is out past its life (%i)', async (code) => {
    const { user } = await openApproved();
    answerOn('delete', '/auth/device-link/:id', () => refusal(code, code === 404 ? 'DEVICE_LINK_EXPIRED' : undefined));
    if (code === 500) await tick(0);
    if (code === 500) vi.setSystemTime(Date.now() + 10 * 60_000);
    await user.click(button("Don't sign in"));
    await title("We couldn't tell if your phone finished");
    expect(within(dialog()).getByText('Check your list of devices.')).toBeInTheDocument();
    await user.click(button('See your devices'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('stays open when the server cannot be told', async () => {
    const { user } = await openApproved();
    answerOn('delete', '/auth/device-link/:id', () => refusal(500));
    await user.click(button("Don't sign in"));
    expect(await within(dialog()).findByText("Couldn't reach the server. Try again.")).toBeInTheDocument();
  });

  it.each([401, 403, 400])('never just closes when the take-back is answered %i', async (code) => {
    const { user } = await openApproved();
    answerOn('delete', '/auth/device-link/:id', () => refusal(code));
    await user.click(button("Don't sign in"));
    await title("We couldn't tell if your phone finished");
    expect(within(dialog()).getByText('Check your list of devices.')).toBeInTheDocument();
  });

  it('stops asking once the approval has lapsed and the server is still out', async () => {
    await openApproved();
    status = { status: 500 };
    await tick(3 * 60_000);
    await title("We couldn't tell if your phone finished");
    const asked = count('status');
    await tick(10 * 60_000);
    expect(count('status')).toBe(asked);
  });

  it('never says it expired when the watch finds the code gone', async () => {
    await openApproved();
    status = { status: 404, errorCode: 'DEVICE_LINK_EXPIRED' };
    await tick();
    await title("We couldn't tell if your phone finished");
  });

  it('asks nothing while hidden, and hears how it went on return', async () => {
    await openApproved();
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'hidden' });
    status = 'done';
    const asked = count('status');
    await tick(20_000);
    expect(count('status')).toBe(asked);
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' });
    act(() => void document.dispatchEvent(new Event('visibilitychange')));
    await title('Your phone is signed in');
  });

  it('an approval that did not arrive can be sent again, and a later "gone" says it cannot tell', async () => {
    let answer = () => refusal(500);
    server.use(
      http.post(`${BASE}/auth/device-link/:id/approve`, () => {
        calls.push('approve');
        return answer();
      }),
    );
    const { user } = await openScanned1s();
    await user.click(button('Sign in this phone'));
    expect(await within(dialog()).findByText("Couldn't reach the server. Try again.")).toBeInTheDocument();
    answer = () => refusal(404, 'DEVICE_LINK_EXPIRED');
    await user.click(button('Sign in this phone'));
    await title("We couldn't tell if your phone finished");
  });
});

describe('what is kept', () => {
  it('puts no password, secret, letters or digits in storage, the caches or the log', async () => {
    const spies = (['error', 'warn', 'info', 'log', 'debug', 'dev'] as const)
      .filter((level) => typeof logger[level as keyof typeof logger] === 'function')
      .map((level) => vi.spyOn(logger, level as 'error'));
    const rendered = await openScanned();
    status = { status: 500 };
    await tick();
    const { queryClient } = rendered;
    const kept = JSON.stringify([
      queryClient.getQueryCache().getAll().map((query) => [query.queryKey, query.state.data]),
      queryClient.getMutationCache().getAll().map((mutation) => mutation.state),
      { ...localStorage },
      { ...sessionStorage },
      spies.flatMap((spy) => spy.mock.calls),
    ]);
    for (const secret of [PASSWORD, SECRET, 'KXRT', '482913', '482 913']) expect(kept).not.toContain(secret);
    spies.forEach((spy) => spy.mockRestore());
  });
});
