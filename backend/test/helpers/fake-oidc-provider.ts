/**
 * An OpenID Connect provider in the test process, with its own keys, on
 * loopback over plain HTTP (so the server under test needs
 * OIDC_ALLOW_INSECURE_HTTP). It checks what a real one checks (client
 * credential, redirect address, PKCE) and misbehaves on request.
 */
import {
  createHash,
  createHmac,
  generateKeyPairSync,
  KeyObject,
  randomUUID,
  sign,
} from 'crypto';
import { createServer, IncomingMessage, Server, ServerResponse } from 'http';
import type { AddressInfo } from 'net';

export interface Misbehaviour {
  /** `iss` of the ID token. */
  tokenIssuer?: string;
  nonce?: string;
  audience?: string;
  /** Sign with a key that isn't in the published set. */
  wrongKey?: boolean;
  algorithm?: 'HS256' | 'none';
  expired?: boolean;
  noAuthTime?: boolean;
  /** Seconds since 1970; default: now. */
  authTime?: number;
  userInfoSubject?: string;
  /** Answer this endpoint with a redirect to `redirectTo`. */
  redirect?: 'discovery' | 'token' | 'userinfo' | 'jwks';
  redirectTo?: string;
  /** Wait this long before answering `/picture`. */
  pictureDelayMs?: number;
  /** Wait this long before every answer. */
  delayMs?: number;
}

interface Grant {
  nonce: string | null;
  challenge: string | null;
  redirectUri: string;
}

const base64url = (value: unknown) =>
  Buffer.from(JSON.stringify(value)).toString('base64url');

const newKey = () => ({
  kid: randomUUID(),
  ...generateKeyPairSync('rsa', { modulusLength: 2048 }),
});

export class FakeOidcProvider {
  readonly clientId = 'semaphore';
  readonly clientSecret = 'fake-provider-client-secret';

  /** The person who signs in. */
  claims: Record<string, unknown> = {
    sub: 'fake-subject-1',
    email: 'person@provider.test',
    name: 'A Person',
    preferred_username: 'person',
  };
  misbehaviour: Misbehaviour = {};
  /** Put into the discovery document; `undefined` removes a field. */
  metadata: Record<string, unknown> = {};
  /** Every request, as `METHOD /path`. */
  requests: string[] = [];
  /** How each token request authenticated the client. */
  clientAuthMethods: string[] = [];

  /** Served at `/picture`; none: 404. */
  picture?: Buffer;
  issuer = '';
  private key = newKey();
  private readonly grants = new Map<string, Grant>();
  private readonly accessTokens = new Set<string>();
  private constructor(private readonly server: Server) {}

  static async start(): Promise<FakeOidcProvider> {
    const server = createServer();
    const provider = new FakeOidcProvider(server);
    server.on('request', (req, res) => void provider.handle(req, res));
    await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
    const { port } = server.address() as AddressInfo;
    provider.issuer = `http://127.0.0.1:${port}`;
    return provider;
  }

  async stop(): Promise<void> {
    this.server.closeAllConnections();
    await new Promise<void>((done) => this.server.close(() => done()));
  }

  /** Back to an honest provider. */
  reset(): void {
    this.misbehaviour = {};
    this.metadata = {};
    this.requests = [];
    this.clientAuthMethods = [];
    this.picture = undefined;
  }

  rotateKey(): void {
    this.key = newKey();
  }

  /**
   * What the browser does: take the authorization URL, sign in, and return the
   * callback address the provider would redirect to.
   */
  authorize(authorizationUrl: string): URL {
    const url = new URL(authorizationUrl);
    const redirectUri = url.searchParams.get('redirect_uri');
    if (!redirectUri || url.searchParams.get('client_id') !== this.clientId) {
      throw new Error('Not a request this provider would accept');
    }
    const code = randomUUID();
    this.grants.set(code, {
      nonce: url.searchParams.get('nonce'),
      challenge: url.searchParams.get('code_challenge'),
      redirectUri,
    });
    const callback = new URL(redirectUri);
    callback.searchParams.set('code', code);
    callback.searchParams.set('state', url.searchParams.get('state') ?? '');
    return callback;
  }

  private discoveryDocument(): Record<string, unknown> {
    return {
      issuer: this.issuer,
      authorization_endpoint: `${this.issuer}/authorize`,
      token_endpoint: `${this.issuer}/token`,
      userinfo_endpoint: `${this.issuer}/userinfo`,
      jwks_uri: `${this.issuer}/jwks`,
      response_types_supported: ['code'],
      subject_types_supported: ['public'],
      id_token_signing_alg_values_supported: ['RS256'],
      claims_supported: ['sub', 'email', 'name', 'auth_time'],
      ...this.metadata,
    };
  }

  private async handle(
    req: IncomingMessage,
    res: ServerResponse,
  ): Promise<void> {
    const { pathname } = new URL(req.url ?? '/', this.issuer);
    this.requests.push(`${req.method} ${pathname}`);
    let body = '';
    for await (const chunk of req) body += String(chunk);
    const { delayMs, redirect, redirectTo } = this.misbehaviour;
    if (delayMs) {
      await new Promise((done) => setTimeout(done, delayMs).unref());
    }

    const endpoint =
      pathname === '/.well-known/openid-configuration'
        ? 'discovery'
        : pathname.slice(1);
    if (redirect === endpoint) {
      res.writeHead(302, {
        location: redirectTo ?? `${this.issuer}/elsewhere`,
      });
      res.end();
      return;
    }

    const json = (status: number, value: unknown) => {
      res.writeHead(status, { 'content-type': 'application/json' });
      res.end(JSON.stringify(value));
    };
    if (endpoint === 'picture' && this.picture) {
      const wait = this.misbehaviour.pictureDelayMs;
      if (wait) await new Promise((done) => setTimeout(done, wait).unref());
      res.writeHead(200, { 'content-type': 'application/octet-stream' });
      res.end(this.picture);
      return;
    }
    if (endpoint === 'discovery') return json(200, this.discoveryDocument());
    if (endpoint === 'jwks') {
      const jwk = this.key.publicKey.export({ format: 'jwk' });
      return json(200, {
        keys: [{ ...jwk, kid: this.key.kid, use: 'sig', alg: 'RS256' }],
      });
    }
    if (endpoint === 'userinfo') {
      const token = req.headers.authorization?.replace(/^Bearer /i, '');
      if (!token || !this.accessTokens.has(token)) {
        return json(401, { error: 'invalid_token' });
      }
      return json(200, {
        ...this.claims,
        sub: this.misbehaviour.userInfoSubject ?? this.claims.sub,
      });
    }
    if (endpoint === 'token') return this.token(req, body, json);
    json(404, { error: 'not_found' });
  }

  private token(
    req: IncomingMessage,
    body: string,
    json: (status: number, value: unknown) => void,
  ): void {
    const params = new URLSearchParams(body);
    const basic = req.headers.authorization?.match(/^Basic (.+)$/i)?.[1];
    const [id, secret] = basic
      ? Buffer.from(basic, 'base64')
          .toString()
          .split(':')
          .map((part) => decodeURIComponent(part.replace(/\+/g, ' ')))
      : [params.get('client_id'), params.get('client_secret')];
    this.clientAuthMethods.push(
      basic ? 'client_secret_basic' : 'client_secret_post',
    );
    if (id !== this.clientId || secret !== this.clientSecret) {
      return json(401, { error: 'invalid_client' });
    }

    const code = params.get('code') ?? '';
    const grant = this.grants.get(code);
    this.grants.delete(code);
    const challenge = createHash('sha256')
      .update(params.get('code_verifier') ?? '')
      .digest('base64url');
    if (
      !grant ||
      grant.redirectUri !== params.get('redirect_uri') ||
      grant.challenge !== challenge
    ) {
      return json(400, { error: 'invalid_grant' });
    }

    const accessToken = randomUUID();
    this.accessTokens.add(accessToken);
    json(200, {
      access_token: accessToken,
      token_type: 'Bearer',
      expires_in: 300,
      id_token: this.idToken(grant),
    });
  }

  private idToken(grant: Grant): string {
    const wrong = this.misbehaviour;
    const now = Math.floor(Date.now() / 1000);
    const payload = base64url({
      iss: wrong.tokenIssuer ?? this.issuer,
      sub: this.claims.sub,
      aud: wrong.audience ?? this.clientId,
      nonce: wrong.nonce ?? grant.nonce,
      iat: now,
      exp: wrong.expired ? now - 600 : now + 300,
      ...(!wrong.noAuthTime && { auth_time: wrong.authTime ?? now }),
    });
    const alg = wrong.algorithm ?? 'RS256';
    const header = base64url({ alg, typ: 'JWT', kid: this.key.kid });
    const signingInput = `${header}.${payload}`;
    if (alg === 'none') return `${signingInput}.`;
    if (alg === 'HS256') {
      const mac = createHmac('sha256', this.clientSecret).update(signingInput);
      return `${signingInput}.${mac.digest('base64url')}`;
    }
    const key: KeyObject = wrong.wrongKey
      ? newKey().privateKey
      : this.key.privateKey;
    const signature = sign('sha256', Buffer.from(signingInput), key);
    return `${signingInput}.${signature.toString('base64url')}`;
  }
}
