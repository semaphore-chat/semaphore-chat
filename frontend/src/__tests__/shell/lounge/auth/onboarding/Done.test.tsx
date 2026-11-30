/**
 * The Lounge wizard's last step: the summary, the setup-token field (only when the
 * server requires one), the one setup request, its server errors, and the success
 * step that signs the new admin in and completes the wizard after two seconds.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { server } from '../../../../msw/server';
import { clearTokens, getAccessToken } from '../../../../../utils/tokenService';
import { DoneStep } from '../../../../../shell/lounge/auth/onboarding/Done';
import { renderStep } from './stepHarness';

const BASE_URL = 'http://localhost:3000';

vi.mock('../../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

function setupOk(): HttpHandler {
  return http.post(`${BASE_URL}/api/onboarding/setup`, () =>
    HttpResponse.json({
      success: true,
      message: 'Instance setup completed successfully',
      adminUserId: 'u1',
    }),
  );
}

const loginOk = http.post(`${BASE_URL}/api/auth/login`, () =>
  HttpResponse.json({ accessToken: 'mock-access-token' }),
);

const draft = {
  adminUsername: 'admin',
  adminPassword: 'correct-horse',
  adminEmail: 'admin@example.com',
  instanceName: 'Acme Corp Chat',
  instanceDescription: 'Where we talk.',
  defaultCommunityName: 'General',
  createDefaultCommunity: true,
  setupTokenRequired: true,
  setupToken: '  secret-token  ',
};

beforeEach(() => {
  clearTokens();
  server.use(setupOk(), loginOk);
});

describe('DoneStep', () => {
  it('summarises what will be created', () => {
    renderStep(DoneStep, draft);
    expect(screen.getByText('Configuration summary')).toBeInTheDocument();
    expect(screen.getByText(/Username: admin • Email: admin@example.com/)).toBeInTheDocument();
    expect(screen.getByText(/Name: Acme Corp Chat • Where we talk\./)).toBeInTheDocument();
    expect(
      screen.getByText(/"General" with #general, #announcements, and voice-chat channels/),
    ).toBeInTheDocument();
  });

  it('asks for the setup token only when the server requires one', () => {
    renderStep(DoneStep, { ...draft, setupTokenRequired: false, setupToken: 'server-token' });
    expect(screen.queryByLabelText('Setup token')).toBeNull();
    expect(screen.getByRole('button', { name: 'Complete setup' })).not.toBeDisabled();
  });

  it('marks the setup token required, off for autocomplete and spellcheck when the operator pastes it', () => {
    renderStep(DoneStep, draft);
    const field = screen.getByLabelText('Setup token');
    expect(field).toBeRequired();
    expect(field).toHaveAttribute('autocomplete', 'off');
    expect(field).toHaveAttribute('spellcheck', 'false');
    expect(field).toHaveValue('  secret-token  ');
  });

  it('does not let Complete setup run without the required token', () => {
    renderStep(DoneStep, { ...draft, setupToken: '   ' });
    expect(screen.getByRole('button', { name: 'Complete setup' })).toBeDisabled();
  });

  it('posts method post and sends the trimmed token, then signs in and completes', async () => {
    const bodies: Record<string, unknown>[] = [];
    const logins: Record<string, unknown>[] = [];
    server.use(
      http.post(`${BASE_URL}/api/onboarding/setup`, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return HttpResponse.json({
          success: true,
          message: 'Instance setup completed successfully',
          adminUserId: 'u1',
        });
      }),
      http.post(`${BASE_URL}/api/auth/login`, async ({ request }) => {
        logins.push((await request.json()) as Record<string, unknown>);
        return HttpResponse.json({ accessToken: 'mock-access-token' });
      }),
    );

    const { user, onComplete } = renderStep(DoneStep, draft);
    const form = screen.getByRole('button', { name: 'Complete setup' }).closest('form');
    expect(form).toHaveAttribute('method', 'post');

    await user.click(screen.getByRole('button', { name: 'Complete setup' }));

    expect(await screen.findByText('Setup complete')).toBeInTheDocument();
    expect(bodies[0]).toEqual({
      adminUsername: 'admin',
      adminPassword: 'correct-horse',
      adminEmail: 'admin@example.com',
      instanceName: 'Acme Corp Chat',
      instanceDescription: 'Where we talk.',
      defaultCommunityName: 'General',
      createDefaultCommunity: true,
      setupToken: 'secret-token',
    });
    expect(logins[0]).toEqual({ username: 'admin', password: 'correct-horse' });
    expect(getAccessToken()).toBe('mock-access-token');
    expect(onComplete).not.toHaveBeenCalled();
    await waitFor(() => expect(onComplete).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it("shows the server's message and keeps the entered token", async () => {
    server.use(
      http.post(`${BASE_URL}/api/onboarding/setup`, () =>
        HttpResponse.json(
          { statusCode: 500, message: 'Internal server error', error: 'Internal Server Error' },
          { status: 500 },
        ),
      ),
    );

    const { user, onComplete } = renderStep(DoneStep, draft);
    await user.click(screen.getByRole('button', { name: 'Complete setup' }));

    expect(await screen.findByText('Internal server error')).toBeInTheDocument();
    expect(screen.getByLabelText('Setup token')).toHaveValue('  secret-token  ');
    expect(onComplete).not.toHaveBeenCalled();
  });

  it('explains a setup token the server refused', async () => {
    server.use(
      http.post(`${BASE_URL}/api/onboarding/setup`, () =>
        HttpResponse.json(
          { statusCode: 409, message: 'Invalid setup token', error: 'Conflict' },
          { status: 409 },
        ),
      ),
    );

    const { user } = renderStep(DoneStep, draft);
    await user.click(screen.getByRole('button', { name: 'Complete setup' }));

    expect(await screen.findByText(/This setup token doesn't match the token in the backend log/)).toBeInTheDocument();
  });

  it('never logs the password or the setup token', async () => {
    const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((method) =>
      vi.spyOn(console, method).mockImplementation(() => {}),
    );
    server.use(
      http.post(`${BASE_URL}/api/onboarding/setup`, () =>
        HttpResponse.json(
          { statusCode: 500, message: 'Internal server error', error: 'Internal Server Error' },
          { status: 500 },
        ),
      ),
    );

    const { user } = renderStep(DoneStep, draft);
    await user.click(screen.getByRole('button', { name: 'Complete setup' }));
    await screen.findByText('Internal server error');

    const printed = spies
      .flatMap((spy) => spy.mock.calls)
      .map((args) => args.map(String).join(' '))
      .join('\n');
    expect(printed).not.toContain('correct-horse');
    expect(printed).not.toContain('secret-token');
  });
});
