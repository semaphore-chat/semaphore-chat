/**
 * The Lounge's reset-password screen (shell/lounge/auth/ResetPasswordScreen.tsx): the token's shape
 * (nothing is sent for a link that cannot be one), the server's refusal, the field rules, and the
 * changed state whose sign-in replaces the token's URL in history.
 */
import { describe, it, expect, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { Route, Routes, useLocation, useNavigationType } from 'react-router-dom';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { server } from '../../../msw/server';
import { renderWithProviders } from '../../../test-utils';
import { KitProvider } from '../../../../kit';
import { ResetPasswordScreen } from '../../../../shell/lounge/auth/ResetPasswordScreen';

const BASE_URL = 'http://localhost:3000';
const TOKEN = 'a'.repeat(64);

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

function Here() {
  const location = useLocation();
  return <div data-testid="here">{`${location.pathname}|${useNavigationType()}`}</div>;
}

function renderReset(path = `/reset-password?token=${TOKEN}`, reset?: HttpHandler) {
  if (reset) server.use(reset);
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/reset-password" element={<ResetPasswordScreen />} />
        <Route path="/login" element={<Here />} />
        <Route path="/forgot-password" element={<Here />} />
      </Routes>
    </KitProvider>,
    { routerProps: { initialEntries: [path] } },
  );
}

async function fillAndSubmit(user: UserEvent) {
  await user.type(await screen.findByLabelText('New password'), 'brand-new-password');
  await user.type(screen.getByLabelText('Confirm new password'), 'brand-new-password');
  await user.click(screen.getByRole('button', { name: 'Reset password' }));
}

describe('the token shape', () => {
  it.each([
    ['missing', '/reset-password'],
    ['too short', '/reset-password?token=abc123'],
    ['not hex', `/reset-password?token=${'z'.repeat(64)}`],
    ['the wrong case', `/reset-password?token=${'A'.repeat(64)}`],
  ])('shows the invalid state for a %s token, and sends nothing', async (_name, path) => {
    const requests: string[] = [];
    renderReset(
      path,
      http.post(`${BASE_URL}/api/auth/reset-password`, () => {
        requests.push('sent');
        return HttpResponse.json({ message: 'ok' });
      }),
    );

    expect(await screen.findByText('This reset link is invalid.')).toBeInTheDocument();
    expect(screen.queryByLabelText('New password')).toBeNull();
    expect(requests).toEqual([]);
  });

  it('offers a new link to the forgot-password screen, replacing the dead URL', async () => {
    const { user } = renderReset('/reset-password');
    await user.click(await screen.findByRole('button', { name: 'Request a new link' }));
    expect(screen.getByTestId('here')).toHaveTextContent('/forgot-password|REPLACE');
  });
});

describe('the form', () => {
  it('posts the token and the new password', async () => {
    let body: unknown;
    const { user } = renderReset(
      `/reset-password?token=${TOKEN}`,
      http.post(`${BASE_URL}/api/auth/reset-password`, async ({ request }) => {
        body = await request.json();
        return HttpResponse.json({ message: 'ok' });
      }),
    );

    const form = (await screen.findByRole('button', { name: 'Reset password' })).closest('form');
    expect(form).toHaveAttribute('method', 'post');
    await fillAndSubmit(user);
    await waitFor(() =>
      expect(body).toEqual({ token: TOKEN, newPassword: 'brand-new-password' }),
    );
  });

  it('checks the password on blur', async () => {
    const { user } = renderReset();
    await user.type(await screen.findByLabelText('New password'), 'short');
    await user.click(screen.getByLabelText('Confirm new password'));
    expect(await screen.findByText('Password must be at least 8 characters.')).toBeInTheDocument();
  });

  it('says inline when the confirmation does not match', async () => {
    const { user } = renderReset();
    await user.type(await screen.findByLabelText('New password'), 'brand-new-password');
    await user.type(screen.getByLabelText('Confirm new password'), 'different-password');
    // The field's reveal button is inside the field; the second tab leaves it.
    await user.tab();
    await user.tab();
    expect(await screen.findByText('Passwords do not match.')).toBeInTheDocument();
  });

  it('clears the mismatch when the password is edited to match', async () => {
    const { user } = renderReset();
    await user.type(await screen.findByLabelText('New password'), 'brand-new-password');
    await user.type(screen.getByLabelText('Confirm new password'), 'different-password');
    await user.tab();
    await user.tab();
    expect(await screen.findByText('Passwords do not match.')).toBeInTheDocument();

    await user.clear(screen.getByLabelText('New password'));
    await user.type(screen.getByLabelText('New password'), 'different-password');
    expect(screen.queryByText('Passwords do not match.')).toBeNull();
  });
});

describe('the server’s answer', () => {
  it('a refused token says it expired or was used, and offers a new link', async () => {
    const { user } = renderReset(
      undefined,
      http.post(`${BASE_URL}/api/auth/reset-password`, () =>
        HttpResponse.json(
          { statusCode: 400, message: 'Invalid or expired reset token' },
          { status: 400 },
        ),
      ),
    );
    await fillAndSubmit(user);

    expect(
      await screen.findByText('This link has expired or was already used.'),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Request a new link' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Password changed' })).toBeNull();
  });

  it('a password the server’s rules refuse shows its message, and keeps the form', async () => {
    const { user } = renderReset(
      undefined,
      http.post(`${BASE_URL}/api/auth/reset-password`, () =>
        HttpResponse.json(
          {
            statusCode: 400,
            message: ['Password must be at least 8 characters'],
            errorCode: 'VALIDATION_FAILED',
          },
          { status: 400 },
        ),
      ),
    );
    await fillAndSubmit(user);

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Password must be at least 8 characters',
    );
    expect(screen.queryByText('This link has expired or was already used.')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Request a new link' })).toBeNull();
    expect(screen.getByLabelText('New password')).toBeInTheDocument();
  });

  it('a request that failed keeps the form to try again', async () => {
    const { user } = renderReset(
      undefined,
      http.post(`${BASE_URL}/api/auth/reset-password`, () => HttpResponse.error()),
    );
    await fillAndSubmit(user);

    expect(await screen.findByRole('alert')).toHaveTextContent("Couldn't reset your password. Try again.");
    expect(screen.getByLabelText('New password')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Request a new link' })).toBeNull();
  });

  it('success says the password changed, jumps nowhere, and sign-in replaces the token URL', async () => {
    const { user } = renderReset(
      undefined,
      http.post(`${BASE_URL}/api/auth/reset-password`, () => HttpResponse.json({ message: 'ok' })),
    );
    await fillAndSubmit(user);

    expect(await screen.findByRole('heading', { name: 'Password changed' })).toBeInTheDocument();
    expect(screen.getByText('You can now sign in with your new password.')).toBeInTheDocument();
    expect(screen.queryByTestId('here')).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(screen.getByTestId('here')).toHaveTextContent('/login|REPLACE');
  });
});
