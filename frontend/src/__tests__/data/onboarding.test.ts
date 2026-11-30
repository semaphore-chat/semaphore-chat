/**
 * The headless onboarding data: where the setup token comes from, the wizard's draft
 * and field rules, the setup body the classic step sends, and the one setup request
 * with the server's message for a refusal.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { createTestQueryClient, createTestWrapper } from '../test-utils';
import {
  createOnboardingDraft,
  onboardingSetupToken,
  setupInstanceBody,
  useOnboardingStatus,
  useSetupInstance,
  validateCommunityName,
  validateEmail,
  validateInstanceDescription,
  validateInstanceName,
  type OnboardingDraft,
} from '../../data/onboarding';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const BASE_URL = 'http://localhost:3000';

const draft = (overrides: Partial<OnboardingDraft> = {}): OnboardingDraft => ({
  ...createOnboardingDraft('', true),
  adminUsername: 'admin',
  adminPassword: 'correct-horse',
  instanceName: 'Acme Corp Chat',
  ...overrides,
});

beforeEach(() => {
  vi.restoreAllMocks();
});

describe('onboardingSetupToken', () => {
  it('is empty when the operator must paste one, even if the server sent one', () => {
    expect(onboardingSetupToken({ setupTokenRequired: true, setupToken: 'ignored' })).toBe('');
  });

  it("is the server's token when it sends one", () => {
    expect(onboardingSetupToken({ setupTokenRequired: false, setupToken: 'server-token' })).toBe(
      'server-token',
    );
  });

  it('is null when the server neither requires nor sends one', () => {
    expect(onboardingSetupToken({ setupTokenRequired: false })).toBeNull();
    expect(onboardingSetupToken({ setupTokenRequired: false, setupToken: '' })).toBeNull();
  });
});

describe('createOnboardingDraft', () => {
  it('starts with the classic defaults and the given token', () => {
    expect(createOnboardingDraft('token', true)).toEqual({
      adminUsername: '',
      adminPassword: '',
      adminPasswordConfirm: '',
      adminEmail: '',
      instanceName: '',
      instanceDescription: '',
      defaultCommunityName: 'General',
      createDefaultCommunity: true,
      setupToken: 'token',
      setupTokenRequired: true,
    });
  });
});

describe('the field rules', () => {
  it('accepts an empty optional email and refuses a malformed one', () => {
    expect(validateEmail('')).toBeNull();
    expect(validateEmail('admin@example.com')).toBeNull();
    expect(validateEmail('not-an-email')).toBe('Please enter a valid email address.');
  });

  it('requires an instance name', () => {
    expect(validateInstanceName('Acme')).toBeNull();
    expect(validateInstanceName('  ')).toBe('Instance name is required.');
  });

  it('refuses an instance name longer than the server allows, counting code points', () => {
    expect(validateInstanceName('a'.repeat(100))).toBeNull();
    expect(validateInstanceName('a'.repeat(101))).toBe(
      'Instance name must be at most 100 characters.',
    );
    // 100 emoji are 200 UTF-16 units but 100 code points: the server accepts them.
    expect(validateInstanceName('😀'.repeat(100))).toBeNull();
  });

  it('refuses an instance description longer than the server allows', () => {
    expect(validateInstanceDescription('')).toBeNull();
    expect(validateInstanceDescription('a'.repeat(500))).toBeNull();
    expect(validateInstanceDescription('a'.repeat(501))).toBe(
      'Instance description must be at most 500 characters.',
    );
  });

  it('requires the first community name only while it is being created', () => {
    expect(validateCommunityName('', true)).toBe(
      'Community name is required when creating a default community.',
    );
    expect(validateCommunityName('  ', true)).toBe(
      'Community name is required when creating a default community.',
    );
    expect(validateCommunityName('', false)).toBeNull();
  });

  it('refuses a community name longer than the server allows, created or not', () => {
    expect(validateCommunityName('a'.repeat(100), true)).toBeNull();
    expect(validateCommunityName('a'.repeat(101), true)).toBe(
      'Community name must be at most 100 characters.',
    );
    expect(validateCommunityName('a'.repeat(101), false)).toBe(
      'Community name must be at most 100 characters.',
    );
  });
});

describe('setupInstanceBody', () => {
  it('trims the setup token and omits empty optional fields, as classic', () => {
    expect(setupInstanceBody(draft({ setupToken: '  token  ' }))).toEqual({
      adminUsername: 'admin',
      adminPassword: 'correct-horse',
      adminEmail: undefined,
      instanceName: 'Acme Corp Chat',
      instanceDescription: undefined,
      defaultCommunityName: 'General',
      createDefaultCommunity: true,
      setupToken: 'token',
    });
  });

  it('keeps the community name even when the community is not created, as classic', () => {
    expect(
      setupInstanceBody(
        draft({ createDefaultCommunity: false, defaultCommunityName: 'Kept', setupToken: 't' }),
      ),
    ).toMatchObject({ createDefaultCommunity: false, defaultCommunityName: 'Kept' });
  });
});

describe('useOnboardingStatus', () => {
  it('reports the status once the server answers', async () => {
    server.use(
      http.get(`${BASE_URL}/api/onboarding/status`, () =>
        HttpResponse.json({
          needsSetup: true,
          hasUsers: false,
          setupTokenRequired: true,
        }),
      ),
    );
    const { result } = renderHook(() => useOnboardingStatus(), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });

    expect(result.current.loading).toBe(true);
    await waitFor(() => expect(result.current.status).toEqual({
      needsSetup: true,
      hasUsers: false,
      setupTokenRequired: true,
    }));
    expect(result.current.error).toBeNull();
  });

  it('reports a failed status, and retry asks again', async () => {
    let calls = 0;
    server.use(
      http.get(`${BASE_URL}/api/onboarding/status`, () => {
        calls += 1;
        return calls === 1
          ? HttpResponse.json(
              { statusCode: 500, message: 'Internal server error', error: 'Internal Server Error' },
              { status: 500 },
            )
          : HttpResponse.json({
              needsSetup: true,
              hasUsers: false,
              setupTokenRequired: true,
            });
      }),
    );
    const { result } = renderHook(() => useOnboardingStatus(), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });

    await waitFor(() => expect(result.current.error).not.toBeNull());
    await act(async () => result.current.retry());
    await waitFor(() => expect(result.current.status?.needsSetup).toBe(true));
    expect(calls).toBe(2);
  });
});

describe('useSetupInstance', () => {
  it('sends the classic body and resolves true once the server accepts it', async () => {
    const bodies: Record<string, unknown>[] = [];
    server.use(
      http.post(`${BASE_URL}/api/onboarding/setup`, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return HttpResponse.json({
          success: true,
          message: 'Instance setup completed successfully',
          adminUserId: 'u1',
        });
      }),
    );
    const { result } = renderHook(() => useSetupInstance(), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });

    let created: boolean | undefined;
    await act(async () => {
      created = await result.current.submit(draft({ setupToken: '  token  ' }));
    });
    expect(created).toBe(true);
    expect(bodies[0]).toMatchObject({ setupToken: 'token', adminUsername: 'admin' });
  });

  it("shows the server's message for a refused setup", async () => {
    server.use(
      http.post(`${BASE_URL}/api/onboarding/setup`, () =>
        HttpResponse.json(
          { statusCode: 409, message: 'Invalid setup token', error: 'Conflict' },
          { status: 409 },
        ),
      ),
    );
    const { result } = renderHook(() => useSetupInstance(), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });

    let created: boolean | undefined;
    await act(async () => {
      created = await result.current.submit(draft({ setupToken: 'wrong' }));
    });
    expect(created).toBe(false);
    await waitFor(() => expect(result.current.error).toBe('Invalid setup token'));
  });

  it('resolves false when the server says the setup did not succeed', async () => {
    server.use(
      http.post(`${BASE_URL}/api/onboarding/setup`, () =>
        HttpResponse.json({ success: false, message: 'No', adminUserId: 'u1' }),
      ),
    );
    const { result } = renderHook(() => useSetupInstance(), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });

    let created: boolean | undefined;
    await act(async () => {
      created = await result.current.submit(draft({ setupToken: 'token' }));
    });
    expect(created).toBe(false);
    expect(result.current.error).toBeNull();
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
    const { result } = renderHook(() => useSetupInstance(), {
      wrapper: createTestWrapper({ queryClient: createTestQueryClient() }),
    });

    await act(async () => {
      await result.current.submit(draft({ setupToken: 'secret-token' }));
    });
    await waitFor(() => expect(result.current.error).toBe('Internal server error'));

    const printed = spies
      .flatMap((spy) => spy.mock.calls)
      .map((args) => args.map(String).join(' '))
      .join('\n');
    expect(printed).not.toContain('correct-horse');
    expect(printed).not.toContain('secret-token');
  });
});
