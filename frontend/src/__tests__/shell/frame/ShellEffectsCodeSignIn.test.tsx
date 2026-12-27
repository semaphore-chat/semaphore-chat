/** The shell says whose account a code signed this browser in to (`useCodeSignInToast`). */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, screen } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { ShellEffects } from '../../../shell/lounge/frame/ShellEffects';
import { setCodeSignInNotice } from '../../../data/codeSignInNotice';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { tokens } from '../../../theme/generated/tokens';
import { server } from '../../msw/server';
import { renderInKit } from '../pieces/replay/replaySetup';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

afterEach(() => {
  setCodeSignInNotice(null);
  vi.useRealTimers();
});

const show = () =>
  renderInKit(
    <>
      <ShellEffects />
      <ToastRegion />
    </>,
  );

describe('after signing in with a code', () => {
  it('names the account for the kit\'s longest time, or until pressed away', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    setCodeSignInNotice({ name: 'Mike (@mallory)' });
    show();
    expect(await screen.findByText('Signed in as Mike (@mallory)')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'OK' })).toBeInTheDocument();
    await act(() => vi.advanceTimersByTimeAsync(tokens.motion.toast + 1000));
    expect(screen.getByText('Signed in as Mike (@mallory)')).toBeInTheDocument();
  });

  it('asks for the profile until it can name an account the sign-in could not', async () => {
    server.use(
      http.get('http://localhost:3000/api/users/profile', () => HttpResponse.error(), { once: true }),
      http.get('http://localhost:3000/api/users/profile', () =>
        HttpResponse.json({ username: 'mallory', displayName: 'Mike' }),
      ),
    );
    setCodeSignInNotice({ name: null });
    show();
    expect(await screen.findByText('Signed in as Mike (@mallory)', {}, { timeout: 4000 })).toBeInTheDocument();
  });
});
