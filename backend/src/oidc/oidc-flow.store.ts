import {
  Inject,
  Injectable,
  Logger,
  ServiceUnavailableException,
} from '@nestjs/common';
import { createHash, randomBytes, timingSafeEqual } from 'crypto';
import type { CookieOptions } from 'express';
import type Redis from 'ioredis';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import type { ProviderIdentity } from './oidc-client';

/** How long one attempt at the provider may take, in seconds. */
export const OIDC_FLOW_TTL_SECONDS = 10 * 60;

const FLOW_PREFIX = 'auth:oidc-flow:';

export type OidcFlowPurpose = 'signIn' | 'link' | 'confirm';

/** What a finished attempt can prove "it's me" for. */
export const OIDC_PROOF_PURPOSES = [
  'approveApp',
  'makeCode',
  'e2eeList',
] as const;
export type OidcProofPurpose = (typeof OIDC_PROOF_PURPOSES)[number];

/**
 * Where an attempt is. It only moves forward, except that a `busy` one goes
 * back to `resolved` when the person may try again (a taken name, a wrong
 * password).
 * - started: the browser was sent to the provider
 * - exchanging: the provider's answer is being checked
 * - returned: the provider's answer waits for `resolve`
 * - resolved: `resolve` asked the person to create or link an account
 * - busy: that is being done
 * - done: it signed someone in; kept for an app approval
 */
export type OidcFlowStatus =
  'started' | 'exchanging' | 'returned' | 'resolved' | 'busy' | 'done';

export interface OidcFlow {
  purpose: OidcFlowPurpose;
  status: OidcFlowStatus;
  /** SHA-256 of the secret in the attempt's cookie. */
  cookieHash: string;
  nonce: string;
  codeVerifier: string;
  /** The settings' revision the attempt started with. */
  revision: number;
  redirectUri: string;
  /** Milliseconds since 1970. */
  startedAt: number;
  /** A desktop or Android app waiting to be approved. */
  codeChallenge?: string;
  /**
   * The one thing it can prove, decided when it starts. Unset for a plain
   * sign-in and for linking.
   */
  proves?: OidcProofPurpose;
  /** The provider's answer, from `returned` on. */
  identity?: ProviderIdentity;
  /** When that answer arrived, in milliseconds since 1970. */
  returnedAt?: number;
  /** The session it belongs to (link, confirm) or made (`done`). */
  userId?: string;
  sessionId?: string;
}

/** One step, so two replicas or a double click can't both take it. */
const MOVE_SCRIPT = `
local value = redis.call('GET', KEYS[1])
if not value then return false end
local flow = cjson.decode(value)
if flow.status ~= ARGV[1] then return false end
for key, field in pairs(cjson.decode(ARGV[3])) do flow[key] = field end
flow.status = ARGV[2]
local next = cjson.encode(flow)
redis.call('SET', KEYS[1], next, 'KEEPTTL')
return next
`;

/** Removes a `done` attempt, so only one caller can use it. */
const TAKE_SCRIPT = `
local value = redis.call('GET', KEYS[1])
if not value then return 0 end
if cjson.decode(value).status ~= 'done' then return 0 end
return redis.call('DEL', KEYS[1])
`;

const sha256 = (value: string) =>
  createHash('sha256').update(value).digest('base64url');

/** The id of the attempt a `state` belongs to: it can't be chosen. */
export const flowIdFor = (state: string) => sha256(state);

/**
 * The attempt's own cookie: one per attempt, so tabs don't break each other.
 * Over https it is `__Host-`, which a sibling subdomain can't plant. Which of
 * the two is decided by the server's own address, never by the request.
 */
export function flowCookie(
  flowId: string,
  redirectUri: string,
): { name: string; options: CookieOptions } {
  const secure = redirectUri.startsWith('https:');
  return {
    name: `${secure ? '__Host-' : ''}oidc-${flowId.slice(0, 12)}`,
    options: { path: '/', httpOnly: true, sameSite: 'lax', secure },
  };
}

export const newFlowSecret = () => {
  const secret = randomBytes(32).toString('base64url');
  return { secret, hash: sha256(secret) };
};

export function secretMatches(
  secret: string | undefined,
  hash: string,
): boolean {
  if (!secret) return false;
  const given = Buffer.from(sha256(secret));
  const expected = Buffer.from(hash);
  return given.length === expected.length && timingSafeEqual(given, expected);
}

/**
 * The running attempts, in Redis so any replica can finish one. Without Redis
 * there is no provider sign-in (503); passwords still work.
 */
@Injectable()
export class OidcFlowStore {
  private readonly logger = new Logger(OidcFlowStore.name);

  constructor(@Inject(REDIS_CLIENT) private readonly redis: Redis) {}

  async create(flowId: string, flow: OidcFlow): Promise<void> {
    await this.run(() =>
      this.redis.set(
        FLOW_PREFIX + flowId,
        JSON.stringify(flow),
        'EX',
        OIDC_FLOW_TTL_SECONDS,
        'NX',
      ),
    );
  }

  async read(flowId: string): Promise<OidcFlow | null> {
    const value = await this.run(() => this.redis.get(FLOW_PREFIX + flowId));
    return value ? (JSON.parse(value) as OidcFlow) : null;
  }

  /** The attempt after the step, or null if it wasn't at `from`. */
  async move(
    flowId: string,
    from: OidcFlowStatus,
    to: OidcFlowStatus,
    patch: Partial<OidcFlow> = {},
  ): Promise<OidcFlow | null> {
    const value = (await this.run(() =>
      this.redis.eval(
        MOVE_SCRIPT,
        1,
        FLOW_PREFIX + flowId,
        from,
        to,
        JSON.stringify(patch),
      ),
    )) as string | null;
    return value ? (JSON.parse(value) as OidcFlow) : null;
  }

  /** Use up a `done` attempt. False if it was gone already. */
  async take(flowId: string): Promise<boolean> {
    const taken = await this.run(() =>
      this.redis.eval(TAKE_SCRIPT, 1, FLOW_PREFIX + flowId),
    );
    return taken === 1;
  }

  async delete(flowId: string): Promise<void> {
    await this.run(() => this.redis.del(FLOW_PREFIX + flowId));
  }

  private async run<T>(command: () => Promise<T>): Promise<T> {
    try {
      return await command();
    } catch (error) {
      this.logger.error(
        `Redis failed for a provider sign-in: ${String(error)}`,
      );
      throw new ServiceUnavailableException(
        'Signing in with the provider is unavailable. Try again later.',
      );
    }
  }
}
