import { FakeOidcProvider } from '../../test/helpers/fake-oidc-provider';
import { OidcClient, OidcProvider, OidcProviderError } from './oidc-client';
import { createProviderFetch } from './provider-fetch';

const REDIRECT_URI = 'https://chat.test/api/auth/oidc/callback';

describe('OidcClient', () => {
  let fake: FakeOidcProvider;
  let client: OidcClient;
  let provider: OidcProvider;

  const newClient = (timeoutMs?: number) =>
    new OidcClient(
      createProviderFetch({ allowInsecure: true, timeoutMs }),
      true,
    );

  /** One whole sign-in, the callback changed by `tamper` on the way. */
  const signIn = async (tamper?: (url: URL) => void) => {
    const { url, ...checks } = await client.authorizeUrl(provider, {
      redirectUri: REDIRECT_URI,
    });
    const callback = fake.authorize(url);
    tamper?.(callback);
    return client.exchange(provider, callback, checks);
  };

  const refusal = async (promise: Promise<unknown>): Promise<string> => {
    const error = await promise.then(
      () => undefined,
      (e: unknown) => e,
    );
    expect(error).toBeInstanceOf(OidcProviderError);
    return (error as OidcProviderError).reason;
  };

  beforeAll(async () => {
    fake = await FakeOidcProvider.start();
  });

  afterAll(async () => {
    await fake.stop();
  });

  beforeEach(() => {
    fake.reset();
    client = newClient();
    provider = {
      issuerUrl: fake.issuer,
      issuer: fake.issuer,
      clientId: fake.clientId,
      clientSecret: fake.clientSecret,
      scopes: 'openid email profile',
      adminClaim: null,
      revision: 1,
    };
  });

  it('sends the browser off with state, nonce and PKCE of its own', async () => {
    const first = await client.authorizeUrl(provider, {
      redirectUri: REDIRECT_URI,
    });
    const second = await client.authorizeUrl(provider, {
      redirectUri: REDIRECT_URI,
      prompt: 'login',
    });
    const query = new URL(first.url).searchParams;

    expect(Object.fromEntries(query)).toMatchObject({
      response_type: 'code',
      client_id: fake.clientId,
      redirect_uri: REDIRECT_URI,
      scope: 'openid email profile',
      state: first.state,
      nonce: first.nonce,
      code_challenge_method: 'S256',
    });
    expect(query.get('code_challenge')).toBeTruthy();
    expect(query.has('prompt')).toBe(false);
    expect(new URL(second.url).searchParams.get('prompt')).toBe('login');
    expect(second.state).not.toBe(first.state);
    expect(second.nonce).not.toBe(first.nonce);
    expect(second.codeVerifier).not.toBe(first.codeVerifier);
  });

  it('turns the answer into the identity', async () => {
    fake.claims.picture = 'https://id.test/me.png';
    fake.claims.chat_role = 'admin';
    provider.adminClaim = 'chat_role';

    await expect(signIn()).resolves.toEqual({
      issuer: fake.issuer,
      subject: 'fake-subject-1',
      email: 'person@provider.test',
      name: 'A Person',
      preferredUsername: 'person',
      picture: 'https://id.test/me.png',
      adminClaim: 'admin',
      authTime: expect.any(Number),
    });
    delete fake.claims.picture;
    delete fake.claims.chat_role;
  });

  it('reads no admin claim from the object itself', async () => {
    provider.adminClaim = 'constructor';

    await expect(signIn()).resolves.toMatchObject({ adminClaim: undefined });
  });

  it('reports an old or missing auth_time as it is', async () => {
    fake.misbehaviour = { authTime: 1000 };
    await expect(signIn()).resolves.toMatchObject({ authTime: 1000 });

    fake.misbehaviour = { noAuthTime: true };
    await expect(signIn()).resolves.toMatchObject({ authTime: undefined });
  });

  it.each([
    [undefined, 'client_secret_basic'],
    [['client_secret_post', 'client_secret_basic'], 'client_secret_basic'],
    [['client_secret_post'], 'client_secret_post'],
  ])(
    'authenticates to the token endpoint (announced: %j)',
    async (announced, used) => {
      fake.metadata = { token_endpoint_auth_methods_supported: announced };

      await signIn();

      expect(fake.clientAuthMethods).toEqual([used]);
      await expect(client.inspect(fake.issuer)).resolves.toMatchObject({
        tokenEndpointAuthMethod: used,
      });
    },
  );

  // T6
  it.each([
    ['another issuer', { tokenIssuer: 'https://evil.test' }, /"iss"/],
    ['another nonce', { nonce: 'replayed' }, /"nonce"/],
    ['another audience', { audience: 'other-client' }, /"aud"/],
    ['another key', { wrongKey: true }, /signature/],
    ['no signature', { algorithm: 'none' as const }, /alg/],
    ['HS256', { algorithm: 'HS256' as const }, /alg/],
    ['past expiry', { expired: true }, /"exp"/],
  ])('refuses an ID token with %s', async (_what, misbehaviour, reason) => {
    fake.misbehaviour = misbehaviour;

    await expect(refusal(signIn())).resolves.toMatch(reason);
  });

  it('refuses HS256 even when the provider announces it', async () => {
    fake.metadata = { id_token_signing_alg_values_supported: ['HS256'] };
    fake.misbehaviour = { algorithm: 'HS256' };

    await expect(refusal(signIn())).resolves.toMatch(/alg/);
  });

  // T7
  it('refuses user info about somebody else', async () => {
    fake.misbehaviour = { userInfoSubject: 'somebody-else' };

    await expect(refusal(signIn())).resolves.toContain('"sub"');
  });

  it('makes do with the ID token when there is no user info', async () => {
    fake.metadata = { userinfo_endpoint: undefined };

    await expect(signIn()).resolves.toMatchObject({
      subject: 'fake-subject-1',
      email: undefined,
    });
  });

  it('refuses a callback with another state, issuer or code', async () => {
    await refusal(signIn((url) => url.searchParams.set('state', 'forged')));
    await refusal(
      signIn((url) => url.searchParams.set('iss', 'https://evil.test')),
    );
    await refusal(signIn((url) => url.searchParams.set('code', 'guessed')));
  });

  it('says what the provider refused, without its secrets', async () => {
    provider.clientSecret = 'not-the-secret-9f8e';

    const reason = await refusal(signIn());

    expect(reason).toContain('invalid_client');
    expect(reason).not.toContain('not-the-secret-9f8e');
  });

  it.each(['state', 'nonce', 'codeVerifier'] as const)(
    'will not exchange without the %s to compare with',
    async (field) => {
      const { url, ...checks } = await client.authorizeUrl(provider, {
        redirectUri: REDIRECT_URI,
      });
      const callback = fake.authorize(url);

      await expect(
        refusal(
          client.exchange(provider, callback, { ...checks, [field]: '' }),
        ),
      ).resolves.toContain('incomplete');
      expect(fake.requests).not.toContain('POST /token');
    },
  );

  it('picks up a new signing key at the next attempt', async () => {
    await signIn();
    fake.rotateKey();

    await refusal(signIn());
    await expect(signIn()).resolves.toMatchObject({
      subject: 'fake-subject-1',
    });
  });

  it('keeps the discovery document until the settings change', async () => {
    const discoveries = () =>
      fake.requests.filter((r) => r.includes('well-known')).length;
    await signIn();
    await signIn();
    expect(discoveries()).toBe(1);

    provider.revision = 2;
    await signIn();
    expect(discoveries()).toBe(2);
  });

  it('refuses a provider that renamed itself since the settings', async () => {
    provider.issuer = 'https://the-old-name.test';

    await expect(refusal(signIn())).resolves.toContain('issuer');
  });

  it('refuses discovery that names another issuer', async () => {
    fake.metadata = { issuer: 'https://evil.test' };

    await expect(refusal(client.inspect(fake.issuer))).resolves.toContain(
      'https://evil.test',
    );
  });

  it.each(['authorization_endpoint', 'token_endpoint', 'jwks_uri'])(
    'refuses a %s that is not a web address',
    async (name) => {
      fake.metadata = { [name]: 'javascript:alert(1)' };

      await expect(refusal(client.inspect(fake.issuer))).resolves.toContain(
        name,
      );
    },
  );

  it('refuses a plain http provider unless the operator allows it', async () => {
    const strict = new OidcClient(
      createProviderFetch({ allowInsecure: false }),
      false,
    );

    await refusal(strict.inspect(fake.issuer));
    expect(fake.requests).toEqual([]);
  });

  // T8, through the library
  it.each(['discovery', 'token', 'userinfo', 'jwks'] as const)(
    'follows no redirect from the %s endpoint',
    async (endpoint) => {
      fake.misbehaviour = { redirect: endpoint };

      await expect(refusal(signIn())).resolves.toContain('redirect');
      expect(fake.requests).not.toContain('GET /elsewhere');
      expect(fake.requests).not.toContain('POST /elsewhere');
    },
  );

  it('gives up on a provider that is slow', async () => {
    client = newClient(200);
    fake.misbehaviour = { delayMs: 1000 };

    await expect(refusal(signIn())).resolves.toMatch(/timed out|timeout/i);
  });
});
