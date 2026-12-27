import {
  BadRequestException,
  Inject,
  Injectable,
  Logger,
} from '@nestjs/common';
import Redis from 'ioredis';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { createHash, randomBytes, timingSafeEqual } from 'crypto';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { DatabaseService } from '@/database/database.service';
import { UserEntity } from '@/user/dto/user-response.dto';
import {
  AuthDesktopSignInEvent,
  RoomEvents,
} from '@/rooms/room-subscription.events';
import { AuthService, DeviceInfo } from './auth.service';
import { isAccountBannedException } from './account-status.util';
import {
  AccessTokenClaims,
  TokenBlacklistService,
} from './token-blacklist.service';
import type { ClientType } from './client-type.util';
import {
  DEVICE_LINK_AFTER_APPROVAL_TTL_SECONDS,
  MARK_DEVICE_LINK_DONE_SCRIPT,
  deviceLinkKey,
} from './device-link.redis';

/**
 * How long an approved grant can be redeemed. The desktop app redeems it
 * the moment the browser hands it the code (a loopback redirect), so a
 * minute is plenty; anything longer only widens the window for a code that
 * leaked through browser history.
 */
export const APPROVED_GRANT_TTL_SECONDS = 60;

const GRANT_PREFIX = 'auth:device-login-grant:';

/** Grant ids: 32 random bytes, base64url (43 characters). */
const GRANT_ID_BYTES = 32;

/**
 * PKCE (RFC 7636): a verifier is 43-128 unreserved characters; an S256
 * challenge is the base64url SHA-256 of it, always 43 characters.
 */
export const CODE_VERIFIER_PATTERN = /^[A-Za-z0-9\-._~]{43,128}$/;
export const CODE_CHALLENGE_PATTERN = /^[A-Za-z0-9_-]{43}$/;
export const GRANT_ID_PATTERN = /^[A-Za-z0-9_-]{43}$/;

/**
 * Where a grant is in its life:
 * - claimed: a new device presented the code a signed-in device shows
 *   (DeviceLinkService) and waits for the person to approve it there;
 * - refused: they said no, closed the code, or took the approval back;
 * - approved: a signed-in user approved it; the requesting device can
 *   redeem it once, with the PKCE verifier, for a session of its own.
 *
 * Sign in with browser (desktop) creates its grant approved: the browser
 * the user is signed in on approves it in the same step.
 */
export type DeviceLoginGrantStatus = 'claimed' | 'refused' | 'approved';

/** The device that asked for (and will redeem) a grant, as it introduced itself. */
export interface DeviceLoginRequesterInfo {
  userAgent?: string;
  ipAddress?: string;
  deviceId?: string;
}

/** The access token a grant was approved with: its session and issue time. */
export interface DeviceLoginApprover {
  jti?: string;
  iat?: number;
  iatMs?: number;
}

export interface DeviceLoginGrant {
  id: string;
  status: DeviceLoginGrantStatus;
  /** S256 PKCE challenge: only the holder of its verifier can redeem. */
  codeChallenge: string;
  /** The device that claimed the code; null for the desktop flow. */
  requesterInfo: DeviceLoginRequesterInfo | null;
  /** A code's claimant as the approver saw it: what its session is named. */
  device?: { name: string; clientType: ClientType };
  /** The user the grant signs in, once approved. */
  userId: string | null;
  /** The session (refresh token family) of the approver's access token. */
  approverFamilyId: string | null;
  approver: DeviceLoginApprover | null;
  /** When it was approved, ms since epoch. */
  approvedAt: number | null;
  /** The code sign-in it belongs to (DeviceLinkService). */
  linkId?: string;
  /** The approver's opaque text for the claimant of a code sign-in. */
  approvalNote?: string;
}

/** Where the grant with this id (the code a device redeems) is kept. */
export function deviceLoginGrantKey(id: string): string {
  return `${GRANT_PREFIX}${createHash('sha256').update(id).digest('hex')}`;
}

/** Whether `verifier` is the one `challenge` was made from (PKCE S256). */
export function pkceVerifierMatches(
  verifier: string,
  challenge: string,
): boolean {
  if (!CODE_VERIFIER_PATTERN.test(verifier)) return false;
  const computed = Buffer.from(
    createHash('sha256').update(verifier).digest('base64url'),
  );
  const expected = Buffer.from(challenge);
  return (
    computed.length === expected.length && timingSafeEqual(computed, expected)
  );
}

/**
 * Takes an approved grant out of Redis in one step: a grant can be redeemed
 * once, and a grant that isn't approved yet stays (its device may ask again
 * once it is). Anything else (missing, expired, unreadable) is nil.
 */
const REDEEM_APPROVED_SCRIPT = `
local value = redis.call('GET', KEYS[1])
if not value then return false end
local ok, grant = pcall(cjson.decode, value)
if not ok or type(grant) ~= 'table' or grant.status ~= 'approved' then
  return false
end
redis.call('DEL', KEYS[1])
return value
`;

/** Why a redeem failed. The API answers all of them the same way. */
export type RedeemFailure =
  'unknown-grant' | 'wrong-verifier' | 'approver-revoked' | 'user-unavailable';

export type RedeemResult =
  | { ok: true; refreshToken: string; accessToken: string; userId: string }
  | { ok: false; reason: RedeemFailure };

/**
 * Grants that let a device sign in through another, already signed-in one:
 * "Sign in with browser" in the apps, and the code a signed-in device shows
 * (DeviceLinkService). Stored in
 * Redis (like RefreshTokenGraceService), keyed by a hash of the grant id so
 * what Redis holds can't be redeemed by itself; the id alone is useless
 * without the PKCE verifier, which never leaves the requesting device.
 */
@Injectable()
export class DeviceLoginGrantService {
  private readonly logger = new Logger(DeviceLoginGrantService.name);

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly databaseService: DatabaseService,
    private readonly authService: AuthService,
    private readonly tokenBlacklistService: TokenBlacklistService,
    private readonly eventEmitter: EventEmitter2,
  ) {}

  /**
   * Create a grant approved by the signed-in user right away (the desktop
   * app's browser sign-in: the user confirmed it in the browser).
   * @param approver - The verified claims of the access token the approval
   *   came with; it must belong to a session (`sid`)
   * @returns The grant id, which the requesting device redeems
   */
  async createApproved(
    codeChallenge: string,
    approver: AccessTokenClaims & { sid: string },
  ): Promise<{ id: string; expiresInSeconds: number }> {
    // The DTO checks it too
    if (!CODE_CHALLENGE_PATTERN.test(codeChallenge)) {
      throw new BadRequestException('Invalid code challenge');
    }
    const id = randomBytes(GRANT_ID_BYTES).toString('base64url');
    const grant: DeviceLoginGrant = {
      id,
      status: 'approved',
      codeChallenge,
      requesterInfo: null,
      userId: approver.sub,
      approverFamilyId: approver.sid,
      approver: { jti: approver.jti, iat: approver.iat, iatMs: approver.iatMs },
      approvedAt: Date.now(),
    };
    await this.redis.set(
      deviceLoginGrantKey(id),
      JSON.stringify(grant),
      'EX',
      APPROVED_GRANT_TTL_SECONDS,
    );
    return { id, expiresInSeconds: APPROVED_GRANT_TTL_SECONDS };
  }

  /**
   * Redeem an approved grant for a new session on the redeeming device.
   * Single use: the grant is gone after the first attempt, right or wrong.
   * Refused when the verifier doesn't match the challenge, or when the
   * approval no longer stands: the approving session ended (logout,
   * revocation), the user's password was reset or the account was banned
   * or deleted since.
   * @param deviceInfo - The REDEEMING device's (user agent, IP, device id):
   *   the new session is that device's, listed and revoked like any other.
   *   A code's session keeps the name and type that were approved.
   */
  async redeem(
    id: string,
    codeVerifier: string,
    deviceInfo: DeviceInfo,
  ): Promise<RedeemResult> {
    const raw = (await this.redis.eval(
      REDEEM_APPROVED_SCRIPT,
      1,
      deviceLoginGrantKey(id),
    )) as string | null;
    const grant = raw ? this.parse(raw) : null;
    if (!grant || !grant.userId || !grant.approverFamilyId) {
      return { ok: false, reason: 'unknown-grant' };
    }

    if (!pkceVerifierMatches(codeVerifier, grant.codeChallenge)) {
      this.logger.warn(
        `Device login grant redeemed with the wrong verifier (user ${grant.userId})`,
      );
      return { ok: false, reason: 'wrong-verifier' };
    }

    // The user as of now, with the password hash issueLoginTokens compares
    // under its lock: a password reset committing after this read refuses
    // the sign-in there; one before it set the cutoff checked below
    const user = await this.databaseService.user.findUnique({
      where: { id: grant.userId },
    });
    if (!user || user.banned) {
      return { ok: false, reason: 'user-unavailable' };
    }

    if (!(await this.approvalStands(grant))) {
      this.logger.warn(
        `Device login grant refused: the approving session of user ${grant.userId} ended or was revoked`,
      );
      return { ok: false, reason: 'approver-revoked' };
    }

    let tokens: { refreshToken: string; accessToken: string };
    try {
      tokens = await this.authService.issueLoginTokens(
        new UserEntity(user),
        grant.device
          ? {
              ...deviceInfo,
              deviceName: grant.device.name,
              clientType: grant.device.clientType,
            }
          : deviceInfo,
      );
    } catch (error) {
      // A ban landing after the read above is the same generic refusal
      if (isAccountBannedException(error)) {
        return { ok: false, reason: 'user-unavailable' };
      }
      throw error;
    }

    if (grant.linkId) await this.markLinkDone(grant.linkId);

    // The user's other sessions hear about the new device. The one that
    // showed the code and approved it already knows.
    const event: AuthDesktopSignInEvent = {
      userId: user.id,
      ipAddress: deviceInfo.ipAddress ?? null,
      ...(grant.linkId ? { exceptSessionId: grant.approverFamilyId } : {}),
    };
    this.eventEmitter.emit(RoomEvents.AUTH_DESKTOP_SIGN_IN, event);

    return { ok: true, ...tokens, userId: user.id };
  }

  /**
   * Tell the device that showed the code that the new one is in. The session
   * exists by now, so a failure only leaves that screen waiting.
   */
  private async markLinkDone(linkId: string): Promise<void> {
    try {
      await this.redis.eval(
        MARK_DEVICE_LINK_DONE_SCRIPT,
        1,
        deviceLinkKey(linkId),
        DEVICE_LINK_AFTER_APPROVAL_TTL_SECONDS,
      );
    } catch {
      this.logger.warn('Could not mark a code sign-in as done');
    }
  }

  /**
   * Whether the session that approved a grant is still live: its refresh
   * tokens exist, and neither it, the access token it approved with nor
   * the user (password reset cutoff) has been revoked since.
   */
  private async approvalStands(grant: DeviceLoginGrant): Promise<boolean> {
    if (!grant.userId || !grant.approverFamilyId) return false;
    const live = await this.databaseService.refreshToken.findFirst({
      where: {
        userId: grant.userId,
        familyId: grant.approverFamilyId,
        consumed: false,
        expiresAt: { gt: new Date() },
      },
      select: { id: true },
    });
    if (!live) return false;
    const revoked = await this.tokenBlacklistService.isRevoked({
      sub: grant.userId,
      sid: grant.approverFamilyId,
      jti: grant.approver?.jti,
      iat: grant.approver?.iat,
      iatMs: grant.approver?.iatMs,
    });
    return !revoked;
  }

  private parse(raw: string): DeviceLoginGrant | null {
    try {
      const grant = JSON.parse(raw) as DeviceLoginGrant;
      return grant && typeof grant === 'object' ? grant : null;
    } catch {
      return null;
    }
  }
}
