import {
  BadRequestException,
  ConflictException,
  ForbiddenException,
  HttpException,
  HttpStatus,
  Inject,
  Injectable,
  Logger,
  NotFoundException,
  ServiceUnavailableException,
} from '@nestjs/common';
import type Redis from 'ioredis';
import { createHash, randomBytes, randomInt, randomUUID } from 'crypto';
import { ErrorCode } from '@semaphore-chat/shared';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { InstanceService } from '@/instance/instance.service';
import { OidcSettingsService } from '@/oidc/oidc-settings.service';
import {
  AuthAttemptLimiter,
  clientRateKey,
} from './auth-attempt-limiter.service';
import { AuthService, DeviceInfo } from './auth.service';
import type { ClientType } from './client-type.util';
import type { AccessTokenClaims } from './token-blacklist.service';
import {
  DeviceLoginGrant,
  deviceLoginGrantKey,
  pkceVerifierMatches,
} from './device-login-grant.service';
import {
  APPROVE_DEVICE_LINK_SCRIPT,
  CLAIM_DEVICE_LINK_SCRIPT,
  DEVICE_LINK_AFTER_APPROVAL_TTL_SECONDS,
  DEVICE_LINK_BY_PREFIX,
  DEVICE_LINK_CLAIMED_TTL_SECONDS,
  DEVICE_LINK_OF_PREFIX,
  DEVICE_LINK_PREFIX,
  DEVICE_LINK_TTL_SECONDS,
  REFUSE_DEVICE_LINK_SCRIPT,
  START_DEVICE_LINK_SCRIPT,
  deviceLinkKey,
} from './device-link.redis';

/** The typed code's letters: no vowels, so it spells nothing (RFC 8628 6.1). */
export const USER_CODE_ALPHABET = 'BCDFGHJKLMNPQRSTVWXZ';
export const USER_CODE_LENGTH = 8;

/** Failed typed codes from one address before its typed codes are refused. */
export const CLAIM_FAILURE_LIMIT = 10;
export const CLAIM_FAILURE_WINDOW_SECONDS = 15 * 60;

export type DeviceLinkStatus = 'waiting' | 'scanned' | 'approved' | 'done';
export type DeviceLinkPollStatus =
  'waiting' | 'approved' | 'refused' | 'expired';

export interface LinkedDevice {
  name: string;
  clientType: ClientType;
}

/** The signed-in session showing a code: a verified access token's claims. */
export type DeviceLinkOwner = AccessTokenClaims & { sid: string };

interface DeviceLink {
  status: DeviceLinkStatus;
  userId: string;
  sessionId: string;
  secretKey: string;
  codeKey: string;
  device?: LinkedDevice;
  digits?: string;
  grantKey?: string;
  /** The new device's opaque text for this session. */
  deviceNote?: string;
}

export function deviceLinkOffException(): ForbiddenException {
  return new ForbiddenException('Signing in with a code is off', {
    description: 'Forbidden',
    errorCode: ErrorCode.DEVICE_LINK_OFF,
  });
}

const usedException = () =>
  new ConflictException('This code was already used', {
    description: 'Conflict',
    errorCode: ErrorCode.DEVICE_LINK_USED,
  });

const expiredException = () =>
  new NotFoundException('This code has expired', {
    description: 'Not Found',
    errorCode: ErrorCode.DEVICE_LINK_EXPIRED,
  });

/** The letters as typed (any case, spaces, dashes), or null if not a code. */
export function normalizeUserCode(typed: string): string | null {
  const letters = typed.replace(/[\s-]/g, '').toUpperCase();
  return letters.length === USER_CODE_LENGTH &&
    [...letters].every((letter) => USER_CODE_ALPHABET.includes(letter))
    ? letters
    : null;
}

function byKey(secretOrLetters: string): string {
  const hash = createHash('sha256').update(secretOrLetters).digest('hex');
  return `${DEVICE_LINK_BY_PREFIX}${hash}`;
}

/**
 * Signing in with a code (QR or typed) that a signed-in device shows: it
 * starts a link, the new device claims it, the signed-in one approves, and the
 * new one redeems a grant at POST /auth/desktop/token
 * (DeviceLoginGrantService). Everything lives in Redis, so any backend copy
 * answers any step, and without Redis every step fails.
 *
 * Never log a secret, code, letters or digits, nor a Redis error object: it
 * carries the command's arguments.
 */
@Injectable()
export class DeviceLinkService {
  private readonly logger = new Logger(DeviceLinkService.name);

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly instanceService: InstanceService,
    private readonly oidcSettings: OidcSettingsService,
    private readonly authService: AuthService,
    private readonly attemptLimiter: AuthAttemptLimiter,
  ) {}

  /** @throws ForbiddenException (DEVICE_LINK_OFF) while an admin has it off */
  async assertOn(): Promise<void> {
    if (!(await this.instanceService.getSettings()).deviceLinkSignIn) {
      throw deviceLinkOffException();
    }
  }

  /**
   * A new code for this session, replacing its open one. The caller has
   * checked that the person proved who they are (proveItsYou).
   */
  async start(owner: DeviceLinkOwner): Promise<{
    id: string;
    secret: string;
    userCode: string;
    serverUrl: string | null;
    expiresInSeconds: number;
  }> {
    const serverUrl = await this.oidcSettings.publicAddress();
    // Again only if the letters are another link's (20^8 of them)
    for (let attempt = 0; attempt < 3; attempt++) {
      const id = randomUUID();
      const secret = randomBytes(32).toString('base64url');
      const userCode = Array.from(
        { length: USER_CODE_LENGTH },
        () => USER_CODE_ALPHABET[randomInt(USER_CODE_ALPHABET.length)],
      ).join('');
      const link: DeviceLink = {
        status: 'waiting',
        userId: owner.sub,
        sessionId: owner.sid,
        secretKey: byKey(secret),
        codeKey: byKey(userCode),
      };
      const started = await this.run(() =>
        this.redis.eval(
          START_DEVICE_LINK_SCRIPT,
          4,
          `${DEVICE_LINK_OF_PREFIX}${owner.sid}`,
          deviceLinkKey(id),
          link.secretKey,
          link.codeKey,
          JSON.stringify(link),
          id,
          DEVICE_LINK_TTL_SECONDS,
          DEVICE_LINK_PREFIX,
        ),
      );
      if (started === 1) {
        return {
          id,
          secret,
          userCode,
          serverUrl,
          expiresInSeconds: DEVICE_LINK_TTL_SECONDS,
        };
      }
    }
    throw new ServiceUnavailableException('Could not make a code. Try again.');
  }

  /**
   * The new device presents the secret or the letters, once. It gets the code
   * it will redeem (bound to its PKCE challenge) and the digits both screens
   * show. Nothing is signed in until the link is approved.
   * @throws NotFoundException (DEVICE_LINK_EXPIRED), ConflictException
   *   (DEVICE_LINK_USED), or a 429 for typed letters after too many failures
   *   from the address
   */
  async claim(
    presented: { secret?: string; userCode?: string },
    codeChallenge: string,
    device: DeviceInfo & { clientType: ClientType },
    deviceNote?: string,
  ): Promise<{ code: string; digits: string; expiresInSeconds: number }> {
    // Loose on purpose: a JSON null is not a value either
    if ((presented.secret == null) === (presented.userCode == null)) {
      throw new BadRequestException('Send a secret or a userCode');
    }
    await this.assertOn();

    // Only the typed letters can be guessed, not the 256-bit secret
    const failures =
      presented.userCode == null
        ? null
        : `device-link-claim-fail:${clientRateKey(device.ipAddress)}`;
    if (failures) await this.countAttempt(failures);

    const value =
      presented.secret ?? normalizeUserCode(presented.userCode as string);
    if (value === null) throw expiredException();

    const code = randomBytes(32).toString('base64url');
    const digits = String(randomInt(1_000_000)).padStart(6, '0');
    const shown: LinkedDevice = {
      name: this.authService.describeDevice(device),
      clientType: device.clientType,
    };
    const grant: DeviceLoginGrant = {
      id: code,
      status: 'claimed',
      codeChallenge,
      requesterInfo: {
        userAgent: device.userAgent,
        ipAddress: device.ipAddress,
        deviceId: device.deviceId,
      },
      device: shown,
      userId: null,
      approverFamilyId: null,
      approver: null,
      approvedAt: null,
    };
    const outcome = await this.run(() =>
      this.redis.eval(
        CLAIM_DEVICE_LINK_SCRIPT,
        2,
        byKey(value),
        deviceLoginGrantKey(code),
        DEVICE_LINK_PREFIX,
        DEVICE_LINK_OF_PREFIX,
        JSON.stringify(shown),
        digits,
        JSON.stringify(grant),
        DEVICE_LINK_CLAIMED_TTL_SECONDS,
        deviceNote ?? '',
      ),
    );
    if (outcome === 'used') throw usedException();
    if (outcome !== 'ok') throw expiredException();

    if (failures) await this.attemptLimiter.undoAttempt(failures);
    return {
      code,
      digits,
      expiresInSeconds: DEVICE_LINK_CLAIMED_TTL_SECONDS,
    };
  }

  /** Counted before the lookup, so guesses sent at once can't all pass. */
  private async countAttempt(failures: string): Promise<void> {
    const attempts = await this.attemptLimiter.recordAttempt(
      failures,
      CLAIM_FAILURE_WINDOW_SECONDS,
    );
    if (attempts > CLAIM_FAILURE_LIMIT) {
      throw new HttpException(
        'Too many wrong codes. Try again later.',
        HttpStatus.TOO_MANY_REQUESTS,
      );
    }
  }

  /** What the signed-in device's screen shows. Only for the session's own. */
  async status(
    id: string,
    owner: DeviceLinkOwner,
  ): Promise<{
    status: DeviceLinkStatus;
    device: LinkedDevice | null;
    digits: string | null;
    expiresInSeconds: number;
    deviceNote?: string;
  }> {
    const [value, ttl] = await this.run(() =>
      Promise.all([
        this.redis.get(deviceLinkKey(id)),
        this.redis.pttl(deviceLinkKey(id)),
      ]),
    );
    const link = value ? (JSON.parse(value) as DeviceLink) : null;
    if (
      !link ||
      ttl <= 0 ||
      link.sessionId !== owner.sid ||
      link.userId !== owner.sub
    ) {
      throw expiredException();
    }
    return {
      status: link.status,
      device: link.device ?? null,
      digits: link.digits ?? null,
      expiresInSeconds: Math.ceil(ttl / 1000),
      ...(link.deviceNote && { deviceNote: link.deviceNote }),
    };
  }

  async approve(
    id: string,
    owner: DeviceLinkOwner,
    approvalNote?: string,
  ): Promise<void> {
    await this.assertOn();
    const outcome = await this.run(() =>
      this.redis.eval(
        APPROVE_DEVICE_LINK_SCRIPT,
        1,
        deviceLinkKey(id),
        owner.sid,
        owner.sub,
        JSON.stringify({
          jti: owner.jti,
          iat: owner.iat,
          iatMs: owner.iatMs,
        }),
        Date.now(),
        DEVICE_LINK_AFTER_APPROVAL_TTL_SECONDS,
        DEVICE_LINK_OF_PREFIX,
        id,
        approvalNote ?? '',
      ),
    );
    this.assertChanged(outcome, 'No device is waiting for this code');
  }

  /**
   * "Don't sign in", the code was closed, or an approval taken back before the
   * new device redeemed it.
   */
  async refuse(id: string, owner: DeviceLinkOwner): Promise<void> {
    const outcome = await this.run(() =>
      this.redis.eval(
        REFUSE_DEVICE_LINK_SCRIPT,
        2,
        deviceLinkKey(id),
        `${DEVICE_LINK_OF_PREFIX}${owner.sid}`,
        owner.sid,
        owner.sub,
        id,
      ),
    );
    this.assertChanged(outcome, 'The new device has signed in already');
  }

  /**
   * The new device asks what became of its claim. A code that isn't a claim
   * of this kind, or a wrong verifier, reads like one that expired.
   */
  async poll(
    code: string,
    codeVerifier: string,
  ): Promise<{ status: DeviceLinkPollStatus; approvalNote?: string }> {
    const value = await this.run(() =>
      this.redis.get(deviceLoginGrantKey(code)),
    );
    const grant = value ? (JSON.parse(value) as DeviceLoginGrant) : null;
    if (
      !grant?.linkId ||
      !pkceVerifierMatches(codeVerifier, grant.codeChallenge)
    ) {
      return { status: 'expired' };
    }
    if (grant.status === 'claimed') return { status: 'waiting' };
    return {
      status: grant.status,
      ...(grant.status === 'approved' &&
        grant.approvalNote && { approvalNote: grant.approvalNote }),
    };
  }

  private assertChanged(outcome: unknown, conflict: string): void {
    if (outcome === 'missing') throw expiredException();
    if (outcome !== 'ok') throw new ConflictException(conflict);
  }

  /** A Redis step: with Redis down, the request fails. */
  private async run<T>(step: () => Promise<T>): Promise<T> {
    try {
      return await step();
    } catch (error) {
      // The message only (see the class)
      this.logger.error(
        `Code sign-in failed in Redis: ${error instanceof Error ? error.message : 'unknown error'}`,
      );
      throw new ServiceUnavailableException(
        'Signing in with a code is unavailable right now',
      );
    }
  }
}
