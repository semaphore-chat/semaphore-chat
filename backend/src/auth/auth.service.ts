import {
  ForbiddenException,
  HttpException,
  HttpStatus,
  Injectable,
  Logger,
  UnauthorizedException,
} from '@nestjs/common';
import { UserService } from '../user/user.service';
import * as bcrypt from 'bcrypt';
import { UserEntity } from '@/user/dto/user-response.dto';
import { JsonWebTokenError, JwtService } from '@nestjs/jwt';
import { DatabaseService } from '@/database/database.service';
import { ConfigService } from '@nestjs/config';
import { Prisma, RefreshToken } from '@prisma/client';
import { Cron, CronExpression } from '@nestjs/schedule';
import { randomUUID } from 'crypto';
import { ErrorCode } from '@semaphore-chat/shared';
import { SessionRevocationService } from './session-revocation.service';
import {
  lockRefreshToken,
  lockUserForLogin,
  lockUserIdentity,
  lockUserForSessionRevocation,
} from './session-lock.util';
import { RefreshTokenGraceService } from './refresh-token-grace.service';
import { isSameClient } from './client-match.util';
import { ClientType } from './client-type.util';
import { databaseNow } from './db-clock.util';
import {
  accountBannedException,
  accountDeletedException,
} from './account-status.util';
import {
  AuthAttemptLimiter,
  LOGIN_FAILURE_LIMIT,
  LOGIN_FAILURE_WINDOW_SECONDS,
  loginFailureGroup,
  loginFailureKey,
  passwordCheckFailureKey,
} from './auth-attempt-limiter.service';
import { SignInNoticeService } from './sign-in-notice.service';

/**
 * How many rotations findGraceSuccessor follows. Each is a refresh within the
 * grace window; more than this in 30 s is not a browser.
 */
const MAX_GRACE_HOPS = 5;

export interface DeviceInfo {
  userAgent?: string;
  ipAddress?: string;
  /**
   * The client install's id (parseDeviceId): a new sign-in replaces the
   * sessions of the same install, and only those
   */
  deviceId?: string;
  /**
   * The kind of client (X-Client-Type), as it says. Stored on the session for
   * showing it and for later device features: decides nothing about security
   */
  clientType?: ClientType;
  /** The client's own name for the device (parseDeviceName). User-supplied. */
  deviceName?: string;
}

/**
 * A refresh token signed and hashed ahead of storing it (bcrypt is slow:
 * done before a transaction takes its locks).
 */
export interface PreparedRefreshToken {
  id: string;
  refreshToken: string;
  tokenHash: string;
}

/**
 * What findGraceSuccessor found for a refresh token presented again within
 * the grace window:
 * - found: the session's current refresh token
 * - other-client: the token was rotated by another client (IP or user
 *   agent): a replayed stolen token
 * - none: nothing to hand out (not remembered, revoked, expired, ...)
 */
export type GraceSuccessor =
  | {
      kind: 'found';
      refreshToken: string;
      sessionId: string | null;
      iat?: number;
      iatMs?: number;
    }
  | { kind: 'other-client' }
  | { kind: 'none' };

/**
 * How long a refresh token rotation stays out of the sessions list
 * (getUserSessions): longer than the grace window, so the list never tells
 * anyone that a stolen, just-rotated token could still be replayed.
 */
export const SESSION_ACTIVITY_DELAY_MS = 60_000;

export interface SessionInfo {
  /** The session id: its token family (the `sid` of its access tokens) */
  id: string;
  deviceName: string;
  ipAddress: string | null;
  createdAt: Date;
  lastUsedAt: Date;
  expiresAt: Date;
  isCurrent: boolean;
}

@Injectable()
export class AuthService {
  private readonly jwtRefreshSecret: string | undefined;
  private readonly logger = new Logger(AuthService.name);
  // Dummy hash for timing-attack prevention - bcrypt.compare() must always run
  private readonly DUMMY_HASH = bcrypt.hashSync(
    'dummy-timing-attack-prevention',
    10,
  );
  constructor(
    private readonly userService: UserService,
    private readonly jwtService: JwtService,
    private readonly databaseService: DatabaseService,
    configService: ConfigService,
    private readonly sessionRevocationService: SessionRevocationService,
    private readonly refreshTokenGraceService: RefreshTokenGraceService,
    private readonly attemptLimiter: AuthAttemptLimiter,
    private readonly signInNotices: SignInNoticeService,
  ) {
    this.jwtRefreshSecret = configService.get<string>('JWT_REFRESH_SECRET');
    if (!this.jwtRefreshSecret) {
      throw new Error('JWT_REFRESH_SECRET not set');
    }
  }

  /**
   * The user, if `pass` is their password.
   * @param ip - The client's address (req.ip): failed attempts are limited
   *   per username and client, so one client's guesses never lock the
   *   account for anyone else.
   */
  async validateUser(
    username: string,
    pass: string,
    ip?: string,
  ): Promise<UserEntity | null> {
    const normalized = username.toLocaleLowerCase();
    // Limit on failed password sign-ins to this username from this client
    // (unknown usernames count too, so it reveals nothing). Existing
    // sessions and other clients are not affected.
    const failures = loginFailureKey(normalized, ip);
    await this.countPasswordAttempt(
      failures,
      normalized,
      'Too many failed sign-in attempts. Try again later.',
    );

    let user: Awaited<ReturnType<UserService['findByUsername']>>;
    try {
      user = await this.userService.findByUsername(normalized);
    } catch (error) {
      // No password was checked, so this was not a try
      await this.attemptLimiter.undoAttempt(failures);
      throw error;
    }
    if (user?.hashedPassword) {
      if (await bcrypt.compare(pass, user.hashedPassword)) {
        await this.attemptLimiter.clear(failures);
        return new UserEntity(user);
      }
    } else {
      // Always run bcrypt.compare to prevent timing-based user enumeration.
      // An account without a password answers like no account at all.
      await bcrypt.compare(pass, this.DUMMY_HASH);
    }
    return null;
  }

  /**
   * Count a password try before the password is checked (a right one clears
   * the count), so tries sent at once can't all pass the limit. In the
   * username's sign-in group: a password reset lifts the limit.
   * @throws HttpException (429) once the limit is reached
   */
  private async countPasswordAttempt(
    key: string,
    username: string,
    refusal: string,
  ): Promise<void> {
    const attempts = await this.attemptLimiter.recordAttempt(
      key,
      LOGIN_FAILURE_WINDOW_SECONDS,
      loginFailureGroup(username),
    );
    if (attempts > LOGIN_FAILURE_LIMIT) {
      throw new HttpException(refusal, HttpStatus.TOO_MANY_REQUESTS);
    }
  }

  /**
   * Whether this is the password of a user who is already signed in. Wrong
   * ones are limited per user, like failed sign-ins: only the user's own
   * sessions get here, so nobody else can use the limit against them.
   * @throws HttpException (429) once the limit is reached
   * @throws ForbiddenException (403 NO_PASSWORD) for an account without one
   */
  async checkPassword(userId: string, password: string): Promise<boolean> {
    const user = await this.userService.findById(userId);
    if (!user) return false;
    if (user.hashedPassword === null) {
      throw new ForbiddenException('This account has no password', {
        description: 'Forbidden',
        errorCode: ErrorCode.NO_PASSWORD,
      });
    }

    const failures = passwordCheckFailureKey(userId);
    await this.countPasswordAttempt(
      failures,
      user.username,
      'Too many wrong passwords. Try again later.',
    );

    if (await bcrypt.compare(password, user.hashedPassword)) {
      await this.attemptLimiter.clear(failures);
      return true;
    }
    return false;
  }

  /**
   * Sign an access token.
   * @param sessionId - The refresh token family the token is issued from
   *   (`sid` claim), so revoking the session revokes its access tokens.
   */
  login(user: UserEntity, sessionId?: string) {
    const jti = randomUUID();
    const payload = {
      username: user.username,
      sub: user.id,
      role: user.role,
      jti,
      ...(sessionId ? { sid: sessionId } : {}),
      // Issue time to the millisecond: `iat` has whole seconds, which can't
      // tell a token from just after a user's cutoff (password reset) from
      // one just before it (#562)
      iatMs: Date.now(),
    };
    return this.jwtService.sign(payload);
  }

  /**
   * Issue the tokens of a new session for a user whose password was just
   * checked (LocalStrategy), or who just signed in at the provider
   * (`identityId`).
   *
   * Serialized with password resets through the user row lock (see
   * session-lock.util): a reset that commits first changed the password, so
   * the login is refused (the password it checked is no longer the
   * account's); one that comes second deletes the refresh token issued here
   * and sets its cutoff after this access token was signed.
   * @param user - The user as loaded when the password was checked, with
   *   the password hash it was checked against (null: no password). For a
   *   provider sign-in, the whole row too: its hash is compared the same way
   * @param options.identityId - The UserIdentity the provider sign-in matched:
   *   refused if it is no longer this user's
   */
  async issueLoginTokens(
    user: UserEntity,
    deviceInfo: DeviceInfo,
    options: { identityId?: string } = {},
  ): Promise<{ refreshToken: string; accessToken: string }> {
    // bcrypt before the transaction: nothing waits on its locks meanwhile
    const prepared = await this.prepareRefreshToken(user.id);
    const tokens = await this.databaseService.$transaction(async (tx) => {
      const current = await lockUserForLogin(tx, user.id);
      if (!current || current.hashedPassword !== user.hashedPassword) {
        this.logger.warn(
          `Login refused: the password of user ${user.id} changed while signing in`,
        );
        throw new UnauthorizedException();
      }
      if (current.banned) {
        this.logger.warn(`Login refused: user ${user.id} is banned`);
        throw accountBannedException();
      }
      const { refreshToken, sessionId, replacedSessionIds } =
        await this.generateRefreshToken(
          user.id,
          deviceInfo,
          tx,
          undefined,
          prepared,
        );
      // After the session tokens, as unlinking locks them: User,
      // RefreshToken, UserIdentity. A refusal here rolls the token back.
      if (
        options.identityId !== undefined &&
        !(await lockUserIdentity(tx, user.id, options.identityId))
      ) {
        this.logger.warn(
          `Login refused: the provider link of user ${user.id} was removed while signing in`,
        );
        throw new UnauthorizedException();
      }
      // Signed before the commit (see above)
      return {
        refreshToken,
        accessToken: this.login(user, sessionId),
        replacedSessionIds,
      };
    });

    // After the commit, like every revocation: the replaced sessions' refresh
    // tokens are gone; now their access tokens, sockets and voice go too
    if (tokens.replacedSessionIds.length > 0) {
      try {
        await this.sessionRevocationService.revokeSessions(
          user.id,
          tokens.replacedSessionIds,
          'SESSION_REVOKED',
        );
      } catch (error) {
        // The sign-in has committed: don't fail it. The replaced sessions
        // can't refresh any more; their access tokens expire on their own.
        this.logger.warn(
          `Could not revoke the sessions replaced by a sign-in of user ${user.id}: ${String(error)}`,
        );
      }
    }
    return {
      refreshToken: tokens.refreshToken,
      accessToken: tokens.accessToken,
    };
  }

  /**
   * The session's current refresh token, for a refresh token presented again
   * within the grace window after it was rotated (see
   * RefreshTokenGraceService): what the rotation that consumed it returned,
   * or what that token was rotated to in turn.
   *
   * Only for the client that did those rotations: each successor row stores
   * the IP and user agent of the refresh that created it, and the request
   * must match them (see isSameClient). Tabs of one browser and a retry
   * after a lost response do. Anyone else holding a rotated token stole it;
   * handing them the live token would let a thief who never rotates ride the
   * victim's session without ever being detected.
   *
   * Hands out an existing token, never a new one, so the session doesn't
   * fork. Call in the refresh's transaction, with the presented token locked
   * (lockRefreshToken).
   * @param client - The presenting request's client
   * @param now - The database's current time (databaseNow)
   */
  async findGraceSuccessor(
    presented: RefreshToken,
    presentedToken: string,
    client: DeviceInfo,
    now: Date,
    tx: Prisma.TransactionClient,
  ): Promise<GraceSuccessor> {
    const none: GraceSuccessor = { kind: 'none' };
    let current = { record: presented, token: presentedToken };
    for (let hop = 0; hop < MAX_GRACE_HOPS; hop++) {
      const successor = await this.refreshTokenGraceService.recall(
        current.record.id,
        current.token,
      );
      if (!successor) return none;

      let claims: { sub: string; jti: string; iat?: number; iatMs?: number };
      try {
        claims = await this.jwtService.verifyAsync(successor, {
          secret: this.jwtRefreshSecret,
        });
      } catch {
        return none;
      }
      // A rotation of the successor in progress finishes first
      await lockRefreshToken(tx, claims.jti);
      const record = await tx.refreshToken.findUnique({
        where: { id: claims.jti },
      });
      if (
        !record ||
        record.userId !== presented.userId ||
        (presented.familyId !== null &&
          record.familyId !== presented.familyId) ||
        record.expiresAt <= new Date()
      ) {
        return none;
      }
      // The rotation that created this successor was another client's
      if (!isSameClient(record, client)) {
        return { kind: 'other-client' };
      }
      if (!record.consumed) {
        return {
          kind: 'found',
          refreshToken: successor,
          sessionId: record.familyId,
          iat: claims.iat,
          iatMs: claims.iatMs,
        };
      }
      if (
        !this.refreshTokenGraceService.isWithinGraceWindow(
          record.consumedAt,
          now,
        )
      ) {
        return none;
      }
      current = { record, token: successor };
    }
    return none;
  }

  /**
   * End a session whose refresh token was reused outside the grace window
   * (a stolen token): delete its refresh tokens, revoke its access tokens
   * and disconnect its sockets.
   */
  async revokeReusedSession(userId: string, familyId: string): Promise<void> {
    await this.databaseService.$transaction(async (tx) => {
      // Serialized with refreshes (see session-lock.util): a rotation of the
      // session in progress completes first and its new token goes too
      await lockUserForSessionRevocation(tx, userId);
      await tx.refreshToken.deleteMany({ where: { familyId, userId } });
      await this.deleteRevokedSessionPush(userId, familyId, tx);
    });
    await this.sessionRevocationService.revokeSessions(
      userId,
      [familyId],
      'SESSION_REVOKED',
    );
  }

  /**
   * Verify a refresh token's signature and expiry and load its user.
   *
   * A token that fails verification (expired, not yet valid, signed with
   * another secret, e.g. after JWT_REFRESH_SECRET was rotated, or
   * malformed) is refused with UnauthorizedException, so clients answer it
   * by signing in again. Other errors (the database) pass on as they are:
   * a 5xx tells clients to try again later.
   * @returns The user, the token id (jti) and when the token was issued
   *   (iat, seconds since epoch, and iatMs, milliseconds, on tokens issued
   *   since #562)
   */
  async verifyRefreshToken(
    refreshToken: string,
    options: { reportDeletedAccount?: boolean } = {},
  ): Promise<[UserEntity, string, number?, number?]> {
    let payload:
      | { sub?: unknown; jti?: unknown; iat?: number; iatMs?: number }
      | undefined;
    try {
      payload = await this.jwtService.verifyAsync(refreshToken, {
        secret: this.jwtRefreshSecret,
        ignoreExpiration: false,
      });
    } catch (error) {
      // TokenExpiredError and NotBeforeError extend JsonWebTokenError
      if (error instanceof JsonWebTokenError) {
        throw new UnauthorizedException('Invalid refresh token');
      }
      throw error;
    }

    if (
      !payload ||
      typeof payload.sub !== 'string' ||
      typeof payload.jti !== 'string'
    ) {
      throw new UnauthorizedException('Could not verify refresh token');
    }

    const user = await this.userService.findById(payload.sub);

    if (!user) {
      if (options.reportDeletedAccount) {
        throw accountDeletedException();
      }
      throw new UnauthorizedException('Could not find user');
    }

    return [new UserEntity(user), payload.jti, payload.iat, payload.iatMs];
  }

  /**
   * Sign a new refresh token and hash it for storing (generateRefreshToken).
   */
  async prepareRefreshToken(userId: string): Promise<PreparedRefreshToken> {
    const id = randomUUID();
    const refreshToken = this.jwtService.sign(
      // iatMs: see login()
      { sub: userId, jti: id, iatMs: Date.now() },
      {
        secret: this.jwtRefreshSecret,
        expiresIn: '30d',
      },
    );
    return { id, refreshToken, tokenHash: await bcrypt.hash(refreshToken, 10) };
  }

  /**
   * Issue a refresh token: store it, as the first token of a new session or
   * the next one of `familyId`.
   *
   * A new session (no `familyId`) replaces the sessions of the same install
   * (`deviceInfo.deviceId`), so signing in again on one device doesn't pile
   * up sessions. Their refresh tokens are deleted here; the caller revokes
   * the rest of them (SessionRevocationService.revokeSessions with
   * `replacedSessionIds`) once the transaction has committed. Without a
   * device id (older clients, API users) nothing is replaced: a user agent
   * isn't a device, and two installs sharing one would sign each other out.
   * @param deviceInfo - For a rotation (`familyId`), `deviceId` is the
   *   session's own, as stored on the token it rotates
   * @param prepared - The token, if signed and hashed already
   *   (prepareRefreshToken); otherwise that is done here
   * @returns The new token, its session id and the ids of the sessions it
   *   replaced
   */
  async generateRefreshToken(
    userId: string,
    deviceInfo?: DeviceInfo,
    tx?: Prisma.TransactionClient,
    familyId?: string,
    prepared?: PreparedRefreshToken,
  ): Promise<{
    refreshToken: string;
    sessionId: string;
    replacedSessionIds: string[];
  }> {
    const {
      id: jti,
      refreshToken,
      tokenHash: hashed,
    } = prepared ?? (await this.prepareRefreshToken(userId));
    const sessionId = familyId ?? randomUUID();
    const client = tx ?? this.databaseService;
    const deviceName = this.describeDevice(deviceInfo);

    const deviceId = deviceInfo?.deviceId;

    // A new session replaces the live sessions of the same install
    let replacedSessionIds: string[] = [];
    if (!familyId && deviceId) {
      const live = await client.refreshToken.findMany({
        where: { userId, deviceId, consumed: false },
        select: { familyId: true },
      });
      replacedSessionIds = [
        ...new Set(live.map((t) => t.familyId).filter((f): f is string => !!f)),
      ];
      if (replacedSessionIds.length > 0) {
        // The whole sessions, with their consumed tokens
        await client.refreshToken.deleteMany({
          where: { userId, familyId: { in: replacedSessionIds } },
        });
        await client.pushSubscription.deleteMany({
          where: { userId, sessionId: { in: replacedSessionIds } },
        });
      }
    }

    await client.refreshToken.create({
      data: {
        id: jti,
        userId,
        tokenHash: hashed,
        expiresAt: new Date(Date.now() + 30 * 24 * 60 * 60 * 1000), // 30 days
        deviceName,
        userAgent: deviceInfo?.userAgent,
        ipAddress: deviceInfo?.ipAddress,
        deviceId,
        clientType: deviceInfo?.clientType,
        lastUsedAt: new Date(),
        familyId: sessionId,
      },
    });

    // The family id is the session id access tokens carry (`sid`)
    return { refreshToken, sessionId, replacedSessionIds };
  }

  /**
   * The name a session is listed under: the client's own, a native client's
   * generic one (its user agent isn't a browser's), or from the user agent.
   */
  describeDevice(deviceInfo?: DeviceInfo): string {
    if (deviceInfo?.deviceName) return deviceInfo.deviceName;
    if (deviceInfo?.clientType === 'desktop-native') {
      return 'Semaphore Chat Desktop';
    }
    if (deviceInfo?.clientType === 'mobile-native') {
      return 'Semaphore Chat Mobile';
    }
    return deviceInfo?.userAgent
      ? this.parseDeviceName(deviceInfo.userAgent)
      : 'Unknown Device';
  }

  /**
   * Parse user agent string into a friendly device name
   */
  private parseDeviceName(userAgent: string): string {
    const ua = userAgent.toLowerCase();

    // Check for Electron app first
    if (ua.includes('electron')) {
      if (ua.includes('windows')) return 'Semaphore Chat Desktop (Windows)';
      if (ua.includes('mac')) return 'Semaphore Chat Desktop (macOS)';
      if (ua.includes('linux')) return 'Semaphore Chat Desktop (Linux)';
      return 'Semaphore Chat Desktop';
    }

    // Check for mobile devices
    if (ua.includes('iphone')) return 'Safari on iPhone';
    if (ua.includes('ipad')) return 'Safari on iPad';
    if (ua.includes('android')) {
      if (ua.includes('chrome')) return 'Chrome on Android';
      if (ua.includes('firefox')) return 'Firefox on Android';
      return 'Browser on Android';
    }

    // Desktop browsers
    let browser = 'Browser';
    if (ua.includes('edg/')) browser = 'Edge';
    else if (ua.includes('chrome')) browser = 'Chrome';
    else if (ua.includes('firefox')) browser = 'Firefox';
    else if (ua.includes('safari')) browser = 'Safari';
    else if (ua.includes('opera') || ua.includes('opr')) browser = 'Opera';

    let os = '';
    if (ua.includes('windows')) os = 'Windows';
    else if (ua.includes('mac os')) os = 'macOS';
    else if (ua.includes('linux')) os = 'Linux';
    else if (ua.includes('cros')) os = 'Chrome OS';

    return os ? `${browser} on ${os}` : browser;
  }

  /**
   * Mark a refresh token as consumed (used for rotation), at the database's
   * time (see databaseNow). Call with the token validated
   * (validateRefreshToken) and locked (lockRefreshToken).
   * @returns The consumed token record (the caller needs its familyId)
   */
  async consumeRefreshToken(
    tokenId: string,
    tx: Prisma.TransactionClient,
  ): Promise<RefreshToken> {
    return tx.refreshToken.update({
      where: { id: tokenId },
      data: { consumed: true, consumedAt: await databaseNow(tx) },
    });
  }

  /**
   * Delete a refresh token outright (used for logout), with the consumed
   * tokens of its session (family).
   *
   * Call with the token checked (checkRefreshToken) before the transaction
   * and the user locked (lockUserForSessionRevocation): this reads it again
   * under the lock, without bcrypt (a token row's hash and family never
   * change), for its current state. A refresh may have rotated it
   * meanwhile (its successor is in the same family and goes too), or a
   * revocation deleted it.
   * @returns The deleted session's id (family id), if it has one
   * @throws UnauthorizedException if the token is gone
   */
  async deleteRefreshToken(
    jti: string,
    tx: Prisma.TransactionClient,
  ): Promise<string | null> {
    const token = await tx.refreshToken.findUnique({ where: { id: jti } });

    if (!token) {
      throw new UnauthorizedException('Invalid refresh token');
    }

    // Delete this token and all tokens in the same family
    if (token.familyId) {
      await tx.refreshToken.deleteMany({
        where: {
          familyId: token.familyId,
        },
      });
      await tx.pushSubscription.deleteMany({
        where: { userId: token.userId, sessionId: token.familyId },
      });
    } else {
      await tx.refreshToken.delete({ where: { id: token.id } });
    }
    return token.familyId;
  }

  /**
   * When the session of a refresh token began: its oldest token's creation.
   * That survives rotation well enough to tell a session older than a day:
   * consumed tokens are kept for a week (cleanExpiredTokens). Ask before the
   * session is deleted.
   */
  async sessionStartedAt(
    token: Pick<RefreshToken, 'familyId' | 'createdAt'>,
    tx: Prisma.TransactionClient,
  ): Promise<Date> {
    if (!token.familyId) return token.createdAt;
    const { _min } = await tx.refreshToken.aggregate({
      where: { familyId: token.familyId },
      _min: { createdAt: true },
    });
    return _min.createdAt ?? token.createdAt;
  }

  /**
   * Check a refresh token against its stored hash, expired or not.
   *
   * Runs bcrypt, so call it before taking locks: a token row's hash never
   * changes, so only a read of its state needs to run under the lock
   * (deleteRefreshToken, reloadRefreshToken).
   * @returns The token record, or null if there is none or it doesn't match
   */
  async checkRefreshToken(
    jti: string,
    refreshToken: string,
  ): Promise<RefreshToken | null> {
    return this.findMatchingToken(jti, refreshToken);
  }

  /**
   * Validate a refresh token against its stored hash and return the full
   * token record (consumed/familyId, for reuse detection).
   *
   * Runs bcrypt, so call it before taking locks: a token row's hash never
   * changes, so only reloadRefreshToken needs to run under the lock.
   */
  async validateRefreshToken(
    jti: string,
    refreshToken: string,
  ): Promise<RefreshToken | null> {
    const token = await this.checkRefreshToken(jti, refreshToken);
    if (token && token.expiresAt > new Date()) {
      return token;
    }

    return null;
  }

  /**
   * Read a refresh token validated before the transaction
   * (validateRefreshToken) again, under its row lock (lockRefreshToken), for
   * its current state: another refresh may have consumed it, or a
   * revocation deleted it, meanwhile.
   * @returns The token, or null if it is gone or expired
   */
  async reloadRefreshToken(
    jti: string,
    tx: Prisma.TransactionClient,
  ): Promise<RefreshToken | null> {
    const token = await tx.refreshToken.findUnique({ where: { id: jti } });
    return token && token.expiresAt > new Date() ? token : null;
  }

  /**
   * Invalidate an entire token family (all tokens from the same login session).
   * Called when refresh token reuse is detected.
   */
  async invalidateTokenFamily(
    familyId: string,
    tx?: Prisma.TransactionClient,
  ): Promise<number> {
    const client = tx ?? this.databaseService;
    const result = await client.refreshToken.deleteMany({
      where: { familyId },
    });
    await client.pushSubscription.deleteMany({
      where: { sessionId: familyId },
    });
    return result.count;
  }

  private async findMatchingToken(jti: string, refreshToken: string) {
    const token = await this.databaseService.refreshToken.findUnique({
      where: { id: jti },
    });

    // Always run bcrypt.compare() to prevent timing attacks
    // If token doesn't exist, compare against dummy hash to maintain consistent timing
    const isMatch = await bcrypt.compare(
      refreshToken,
      token?.tokenHash ?? this.DUMMY_HASH,
    );

    if (isMatch && token) {
      return token;
    }

    return null;
  }

  @Cron(CronExpression.EVERY_DAY_AT_6AM)
  async cleanExpiredTokens() {
    const [expired, consumed] = await Promise.all([
      this.databaseService.refreshToken.deleteMany({
        where: { expiresAt: { lt: new Date() } },
      }),
      this.databaseService.refreshToken.deleteMany({
        where: {
          consumed: true,
          consumedAt: { lt: new Date(Date.now() - 7 * 24 * 60 * 60 * 1000) },
        },
      }),
    ]);

    // Subscriptions of sessions with no token left. The ended sessions first,
    // then their rows by id: a row that moves to a live session meanwhile no
    // longer matches (a session id is never used again).
    const ended = await this.databaseService.$queryRaw<{ sessionId: string }[]>`
      SELECT DISTINCT p."sessionId" FROM "PushSubscription" p
      WHERE p."sessionId" IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM "RefreshToken" t WHERE t."familyId" = p."sessionId")`;
    let subscriptions = await this.databaseService.$executeRaw`
      DELETE FROM "PushSubscription"
      WHERE "sessionId" = ANY(${ended.map((row) => row.sessionId)}::text[])`;
    // Those with no session (made before they were tied to one) of users who
    // are signed in nowhere
    subscriptions += await this.databaseService.$executeRaw`
      DELETE FROM "PushSubscription" p
      WHERE p."sessionId" IS NULL AND NOT EXISTS (
        SELECT 1 FROM "RefreshToken" t WHERE t."userId" = p."userId")`;

    this.logger.log(`Cleaned up ${subscriptions} ended push subscriptions.`);
    this.logger.log(
      `Cleaned up ${expired.count} expired and ${consumed.count} consumed refresh tokens.`,
    );
  }

  /**
   * The user's active sessions: token families with a live refresh token.
   *
   * A session is listed by its session id (its family id, the `sid` of its
   * access tokens), which rotations don't change. Its activity (last used,
   * IP address, expiry, device) is that of its newest token issued more than
   * SESSION_ACTIVITY_DELAY_MS ago, or of its first token if all are newer.
   * So the list only shows a rotation once its grace window is over: polling
   * it can't tell the holder of a stolen token when to replay it. Its
   * `createdAt` is its oldest token's (the sign-in, until consumed tokens
   * are cleaned up after a week).
   * @param currentTokenId - The refresh token the request came with, if
   *   any: its session is the current one
   */
  async getUserSessions(
    userId: string,
    currentTokenId?: string,
  ): Promise<SessionInfo[]> {
    const live = await this.databaseService.refreshToken.findMany({
      where: {
        userId,
        expiresAt: { gt: new Date() },
        consumed: false,
      },
      select: {
        id: true,
        familyId: true,
        deviceName: true,
        ipAddress: true,
        createdAt: true,
        lastUsedAt: true,
        expiresAt: true,
      },
    });
    if (live.length === 0) return [];

    const current = currentTokenId
      ? await this.databaseService.refreshToken.findFirst({
          where: { id: currentTokenId, userId },
          select: { id: true, familyId: true },
        })
      : null;
    const currentSessionId = current
      ? (current.familyId ?? current.id)
      : undefined;

    const familyIds = [
      ...new Set(
        live.map((t) => t.familyId).filter((f): f is string => f !== null),
      ),
    ];
    const snapshots = familyIds.length
      ? await this.databaseService.$queryRaw<
          {
            familyId: string;
            deviceName: string | null;
            ipAddress: string | null;
            lastUsedAt: Date;
            expiresAt: Date;
            sessionCreatedAt: Date;
          }[]
        >`
          SELECT DISTINCT ON (t."familyId")
            t."familyId", t."deviceName", t."ipAddress", t."lastUsedAt",
            t."expiresAt",
            MIN(t."createdAt") OVER (PARTITION BY t."familyId")
              AS "sessionCreatedAt"
          FROM "RefreshToken" t
          CROSS JOIN (
            SELECT (clock_timestamp() AT TIME ZONE 'UTC')
              - make_interval(secs => ${SESSION_ACTIVITY_DELAY_MS / 1000}::double precision)
              AS "cutoff"
          ) c
          WHERE t."userId" = ${userId} AND t."familyId" = ANY(${familyIds})
          ORDER BY t."familyId",
            (t."createdAt" <= c."cutoff") DESC,
            CASE WHEN t."createdAt" <= c."cutoff" THEN t."createdAt" END
              DESC NULLS LAST,
            t."createdAt" ASC`
      : [];

    const sessions: SessionInfo[] = snapshots.map((snapshot) => ({
      id: snapshot.familyId,
      deviceName: snapshot.deviceName || 'Unknown Device',
      ipAddress: snapshot.ipAddress,
      createdAt: snapshot.sessionCreatedAt,
      lastUsedAt: snapshot.lastUsedAt,
      expiresAt: snapshot.expiresAt,
      isCurrent: snapshot.familyId === currentSessionId,
    }));
    // Tokens from before token families: each is a session of its own
    for (const token of live.filter((t) => t.familyId === null)) {
      sessions.push({
        id: token.id,
        deviceName: token.deviceName || 'Unknown Device',
        ipAddress: token.ipAddress,
        createdAt: token.createdAt,
        lastUsedAt: token.lastUsedAt,
        expiresAt: token.expiresAt,
        isCurrent: token.id === currentSessionId,
      });
    }
    return sessions.sort(
      (a, b) => b.lastUsedAt.getTime() - a.lastUsedAt.getTime(),
    );
  }

  /**
   * The current refresh token of a session (`sid`), if the session is alive:
   * how a request that doesn't carry its refresh token names its session.
   */
  async findLiveTokenIdOfSession(
    userId: string,
    sessionId: string,
  ): Promise<string | undefined> {
    const token = await this.databaseService.refreshToken.findFirst({
      where: { userId, familyId: sessionId, consumed: false },
      select: { id: true },
    });
    return token?.id;
  }

  /**
   * The push subscriptions that go when one session is revoked: its own, and
   * the user's subscriptions with no session (made before they were tied to
   * one), which may be that session's device. The user's other devices
   * subscribe again when they next open the app.
   *
   * Call after deleting the session's tokens (lock order, see
   * session-lock.util).
   */
  private async deleteRevokedSessionPush(
    userId: string,
    familyId: string | null,
    tx: Prisma.TransactionClient,
  ): Promise<void> {
    await tx.pushSubscription.deleteMany({
      where: {
        userId,
        OR: [
          { sessionId: null },
          ...(familyId ? [{ sessionId: familyId }] : []),
        ],
      },
    });
  }

  /**
   * Revoke a specific session: delete its refresh tokens, revoke the access
   * tokens issued from it and disconnect its sockets.
   * @param sessionId - The session's id, as getUserSessions lists it (its
   *   family id). The id of one of its refresh tokens works too: clients
   *   from before sessions were listed by family id send that.
   */
  async revokeSession(userId: string, sessionId: string): Promise<boolean> {
    const familyId = await this.databaseService.$transaction((tx) =>
      this.revokeSessionInTransaction(tx, userId, sessionId),
    );
    if (familyId === undefined) return false;

    if (familyId) {
      await this.sessionRevocationService.revokeSessions(
        userId,
        [familyId],
        'SESSION_REVOKED',
      );
    }

    return true;
  }

  /**
   * The database part of revokeSession, for a caller whose own change must
   * commit together with it. After the commit, revoke the session's access
   * tokens and disconnect its sockets (SessionRevocationService).
   * @returns The session's family id (null for a token from before token
   *   families), or undefined if there is no such session
   */
  async revokeSessionInTransaction(
    tx: Prisma.TransactionClient,
    userId: string,
    sessionId: string,
  ): Promise<string | null | undefined> {
    // Serialized with refreshes (see session-lock.util)
    await lockUserForSessionRevocation(tx, userId);
    const token = await tx.refreshToken.findFirst({
      // userId: a user can only revoke their own sessions
      where: { userId, OR: [{ familyId: sessionId }, { id: sessionId }] },
      select: { id: true, familyId: true, deviceId: true },
    });
    if (!token) return undefined;

    // Before the commit: forgetting a device only ever adds a notice
    await this.signInNotices.forgetDevice(userId, token.deviceId);

    await tx.refreshToken.deleteMany({
      where: token.familyId
        ? { familyId: token.familyId, userId }
        : { id: token.id, userId },
    });
    await this.deleteRevokedSessionPush(userId, token.familyId, tx);
    return token.familyId;
  }

  /**
   * Revoke all sessions except the current one: delete their refresh tokens,
   * revoke the access tokens issued from them and disconnect their sockets.
   */
  async revokeAllOtherSessions(
    userId: string,
    currentTokenId: string,
  ): Promise<number> {
    const { count, otherFamilyIds } = await this.databaseService.$transaction(
      (tx) =>
        this.revokeAllOtherSessionsInTransaction(tx, userId, currentTokenId),
    );

    await this.sessionRevocationService.revokeSessions(
      userId,
      otherFamilyIds,
      'SESSION_REVOKED',
    );

    return count;
  }

  /**
   * The database part of revokeAllOtherSessions, as
   * revokeSessionInTransaction is for revokeSession.
   * @param currentTokenId - The token whose session stays; without one,
   *   every session ends
   * @returns How many tokens went, and the sessions whose access tokens and
   *   sockets are to be revoked after the commit
   */
  async revokeAllOtherSessionsInTransaction(
    tx: Prisma.TransactionClient,
    userId: string,
    currentTokenId: string | undefined,
  ): Promise<{ count: number; otherFamilyIds: string[] }> {
    // Serialized with refreshes (see session-lock.util)
    await lockUserForSessionRevocation(tx, userId);
    // Before the commit: forgetting devices only ever adds a notice
    await this.signInNotices.forgetDevices(userId);
    const current = currentTokenId
      ? await tx.refreshToken.findFirst({
          where: { id: currentTokenId, userId },
          select: { familyId: true },
        })
      : null;
    const currentFamilyId = current?.familyId ?? null;
    const notCurrent = currentTokenId ? { id: { not: currentTokenId } } : {};

    const others = await tx.refreshToken.findMany({
      where: { userId, ...notCurrent },
      select: { familyId: true },
    });
    const familyIds = [
      ...new Set(
        others
          .map((t) => t.familyId)
          .filter((f): f is string => !!f && f !== currentFamilyId),
      ),
    ];

    const result = await tx.refreshToken.deleteMany({
      where: {
        userId,
        ...notCurrent,
        OR: [{ familyId: { in: familyIds } }, { familyId: null }],
      },
    });
    // All of them, including those from before subscriptions were tied
    // to a session: "sign out everywhere else" is what you do when a
    // device isn't yours any more. This device gives its own back
    // afterwards (SessionsSettings, and usePushNotifications on mount):
    // the others have no session to do so.
    await tx.pushSubscription.deleteMany({ where: { userId } });
    return { count: result.count, otherFamilyIds: familyIds };
  }
}
