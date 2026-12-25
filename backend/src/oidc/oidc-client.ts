/**
 * The only file that imports `openid-client`. It discovers the provider,
 * builds the address the browser goes to and turns the provider's answer into
 * checked claims. Every request goes through `provider-fetch`.
 */
import * as openid from 'openid-client';
import type { ProviderFetch } from './provider-fetch';

/** How long a discovery document and the provider's keys are kept. */
const CACHE_MS = 60 * 60 * 1000;

/** A provider that is switched on, with its secret readable. */
export interface OidcProvider {
  issuerUrl: string;
  /** What discovery answered when the settings were saved. */
  issuer: string;
  clientId: string;
  clientSecret: string;
  scopes: string;
  adminClaim: string | null;
  revision: number;
}

export interface ProviderInfo {
  issuer: string;
  tokenEndpointAuthMethod: 'client_secret_basic' | 'client_secret_post';
  hasUserInfo: boolean;
  /** Whether the provider lists `auth_time` among its claims. */
  reportsAuthTime: boolean;
  signingAlgorithms: string[];
}

export interface AuthorizationRequest {
  url: string;
  state: string;
  nonce: string;
  codeVerifier: string;
}

export interface ExchangeChecks {
  state: string;
  nonce: string;
  codeVerifier: string;
}

export interface ProviderIdentity {
  issuer: string;
  subject: string;
  email?: string;
  name?: string;
  preferredUsername?: string;
  picture?: string;
  adminClaim?: string;
  /** When the person signed in at the provider, in seconds since 1970. */
  authTime?: number;
}

/** The provider, or its answer, is wrong. `reason` is safe to log and show. */
export class OidcProviderError extends Error {
  constructor(readonly reason: string) {
    super(reason);
  }
}

/**
 * What went wrong, without the parts of a library error that carry the
 * provider's answer (claims, tokens).
 */
function reasonFor(error: unknown): string {
  if (error instanceof OidcProviderError) return error.reason;
  if (!(error instanceof Error)) return 'Unknown error';
  const parts = [error.message];
  const { error: oauthCode, cause } = error as Error & {
    error?: unknown;
    cause?: unknown;
  };
  if (typeof oauthCode === 'string') parts.push(oauthCode);
  if (cause instanceof URLSearchParams) {
    parts.push(cause.get('error') ?? '');
  } else if (cause instanceof Error) {
    parts.push(cause.message);
    if (cause.cause instanceof Error) parts.push(cause.cause.message);
  } else if (cause && typeof cause === 'object') {
    // An issuer that doesn't match the address is the usual setup mistake
    const { attribute, body } = cause as {
      attribute?: unknown;
      body?: { issuer?: unknown };
    };
    if (attribute === 'issuer' && typeof body?.issuer === 'string') {
      parts.push(`the provider names itself ${body.issuer}`);
    }
  }
  return parts.filter(Boolean).join(': ').slice(0, 300);
}

const text = (value: unknown): string | undefined =>
  typeof value === 'string' && value ? value : undefined;

export class OidcClient {
  private cached?: {
    key: string;
    until: number;
    configuration: Promise<openid.Configuration>;
  };

  constructor(
    private readonly fetch: ProviderFetch,
    private readonly allowInsecure: boolean,
  ) {}

  /** Discovery only: no credential is sent. */
  async inspect(issuerUrl: string): Promise<ProviderInfo> {
    const configuration = await this.discover(issuerUrl, 'discovery-only', '');
    const metadata = configuration.serverMetadata();
    return {
      issuer: metadata.issuer,
      tokenEndpointAuthMethod: authMethod(metadata),
      hasUserInfo: Boolean(metadata.userinfo_endpoint),
      reportsAuthTime: Boolean(
        metadata.claims_supported?.includes('auth_time'),
      ),
      signingAlgorithms:
        metadata.id_token_signing_alg_values_supported?.slice() ?? [],
    };
  }

  /**
   * Where to send the browser, with a fresh `state`, `nonce` and PKCE verifier
   * to keep until the answer comes back.
   */
  async authorizeUrl(
    provider: OidcProvider,
    options: { redirectUri: string; prompt?: 'login' },
  ): Promise<AuthorizationRequest> {
    const configuration = await this.configurationFor(provider);
    const state = openid.randomState();
    const nonce = openid.randomNonce();
    const codeVerifier = openid.randomPKCECodeVerifier();
    const url = openid.buildAuthorizationUrl(configuration, {
      redirect_uri: options.redirectUri,
      scope: provider.scopes,
      state,
      nonce,
      code_challenge: await openid.calculatePKCECodeChallenge(codeVerifier),
      code_challenge_method: 'S256',
      ...(options.prompt && { prompt: options.prompt }),
    });
    return { url: url.href, state, nonce, codeVerifier };
  }

  /**
   * Redeem the code in `callbackUrl`: the redirect address the request was
   * made with, plus the query the provider added.
   */
  async exchange(
    provider: OidcProvider,
    callbackUrl: URL,
    checks: ExchangeChecks,
  ): Promise<ProviderIdentity> {
    // The library would read a missing one as "don't check"
    if (!checks.state || !checks.nonce || !checks.codeVerifier) {
      throw new OidcProviderError('The sign-in attempt is incomplete');
    }
    const configuration = await this.configurationFor(provider);
    try {
      const tokens = await openid.authorizationCodeGrant(
        configuration,
        callbackUrl,
        {
          expectedState: checks.state,
          expectedNonce: checks.nonce,
          pkceCodeVerifier: checks.codeVerifier,
          idTokenExpected: true,
        },
      );
      const idToken = tokens.claims();
      if (!idToken) {
        throw new OidcProviderError('The provider sent no ID token');
      }
      const { issuer, userinfo_endpoint } = configuration.serverMetadata();
      // Refused unless its `sub` is the ID token's
      const userInfo = userinfo_endpoint
        ? await openid.fetchUserInfo(
            configuration,
            tokens.access_token,
            idToken.sub,
          )
        : undefined;
      const claims: Record<string, unknown> = { ...idToken, ...userInfo };
      const adminClaim = provider.adminClaim;
      return {
        issuer,
        subject: idToken.sub,
        email: text(claims.email),
        name: text(claims.name),
        preferredUsername: text(claims.preferred_username),
        picture: text(claims.picture),
        adminClaim:
          adminClaim && Object.hasOwn(claims, adminClaim)
            ? text(claims[adminClaim])
            : undefined,
        authTime:
          typeof idToken.auth_time === 'number' ? idToken.auth_time : undefined,
      };
    } catch (error) {
      // The provider may have a new signing key: fetch its keys again
      this.cached = undefined;
      throw new OidcProviderError(reasonFor(error));
    }
  }

  private async configurationFor(
    provider: OidcProvider,
  ): Promise<openid.Configuration> {
    const key = JSON.stringify([
      provider.revision,
      provider.issuerUrl,
      provider.clientId,
    ]);
    if (this.cached?.key !== key || this.cached.until <= Date.now()) {
      this.cached = {
        key,
        until: Date.now() + CACHE_MS,
        configuration: this.discover(
          provider.issuerUrl,
          provider.clientId,
          provider.clientSecret,
        ),
      };
    }
    const entry = this.cached;
    try {
      const configuration = await entry.configuration;
      // Links are kept by issuer, so it can't change unnoticed
      if (configuration.serverMetadata().issuer !== provider.issuer) {
        throw new OidcProviderError(
          "The provider's issuer is not the one in the settings. Save them again.",
        );
      }
      return configuration;
    } catch (error) {
      if (this.cached === entry) this.cached = undefined;
      throw error;
    }
  }

  private async discover(
    issuerUrl: string,
    clientId: string,
    clientSecret: string,
  ): Promise<openid.Configuration> {
    try {
      const configuration = await openid.discovery(
        new URL(issuerUrl),
        clientId,
        undefined,
        (server, client, body, headers) =>
          (authMethod(server) === 'client_secret_basic'
            ? openid.ClientSecretBasic(clientSecret)
            : openid.ClientSecretPost(clientSecret))(
            server,
            client,
            body,
            headers,
          ),
        {
          [openid.customFetch]: this.fetch,
          execute: [
            // ID tokens' signatures are not checked without this
            openid.enableNonRepudiationChecks,
            ...(this.allowInsecure ? [openid.allowInsecureRequests] : []),
          ],
        },
      );
      this.checkEndpoints(configuration.serverMetadata());
      return configuration;
    } catch (error) {
      throw new OidcProviderError(reasonFor(error));
    }
  }

  /**
   * The browser is sent to `authorization_endpoint`, so an address like
   * `javascript:` there would run on our own page.
   */
  private checkEndpoints(metadata: Readonly<openid.ServerMetadata>): void {
    const allowed = this.allowInsecure ? ['https:', 'http:'] : ['https:'];
    for (const name of [
      'authorization_endpoint',
      'token_endpoint',
      'jwks_uri',
    ] as const) {
      const value = metadata[name];
      if (
        !value ||
        !URL.canParse(value) ||
        !allowed.includes(new URL(value).protocol)
      ) {
        throw new OidcProviderError(
          `The provider's ${name} is missing or not an ${this.allowInsecure ? 'http(s)' : 'https'} address`,
        );
      }
    }
  }
}

/** Basic when the provider announces it or announces nothing, else post. */
function authMethod(
  metadata: Readonly<openid.ServerMetadata>,
): ProviderInfo['tokenEndpointAuthMethod'] {
  const announced = metadata.token_endpoint_auth_methods_supported;
  return !announced || announced.includes('client_secret_basic')
    ? 'client_secret_basic'
    : 'client_secret_post';
}
