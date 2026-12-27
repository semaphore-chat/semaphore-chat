import { Inject, Injectable, Logger } from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { JwtService } from '@nestjs/jwt';
import type Redis from 'ioredis';
import { DatabaseService } from '@/database/database.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import {
  AuthDesktopSignInEvent,
  RoomEvents,
} from '@/rooms/room-subscription.events';
import {
  forgetRememberedDevices,
  REMEMBERED_DEVICE_LIMIT,
  REMEMBERED_DEVICE_TTL_SECONDS,
  rememberedDevicesKey,
} from './remembered-devices.util';

/** A session has to be this old at sign-out for its install to stay known. */
export const REMEMBER_AFTER_SESSION_AGE_MS = 24 * 60 * 60 * 1000;
/** How long a sign-in or a sign-out waits for Redis here. */
export const DEVICE_STORE_TIMEOUT_MS = 1000;

/** Stop waiting for `command` after DEVICE_STORE_TIMEOUT_MS. */
async function bounded<T>(command: Promise<T>): Promise<T> {
  let timer: NodeJS.Timeout | undefined;
  const timeout = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(
      () => reject(new Error('Redis did not answer in time')),
      DEVICE_STORE_TIMEOUT_MS,
    );
  });
  try {
    return await Promise.race([command, timeout]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * The "signed in on another device" notice for a sign-in by password or at
 * the provider from a device that is new to the account. A device is known
 * while the account has a session of it, or after it signed out of a session
 * at least a day old (rememberDevice), until the account's sessions are ended
 * for it (forgetDevice, forgetDevices). Nothing here ever fails a sign-in, a
 * sign-out or a revocation.
 */
@Injectable()
export class SignInNoticeService {
  private readonly logger = new Logger(SignInNoticeService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly jwtService: JwtService,
    private readonly eventEmitter: EventEmitter2,
  ) {}

  /**
   * Whether a sign-in from this install is one to tell the account about. Ask
   * before the session is made. No when the account has no session to tell
   * (as on its first sign-in), or when the database can't say. A client
   * without a device id is always new, and so is one the database doesn't
   * know while Redis can't answer.
   */
  async isNewDevice(userId: string, deviceId?: string): Promise<boolean> {
    try {
      const sessions = await this.databaseService.refreshToken.count({
        where: { userId, consumed: false, expiresAt: { gt: new Date() } },
      });
      if (sessions === 0) return false;
      if (!deviceId) return true;
      const own = await this.databaseService.refreshToken.count({
        where: { userId, deviceId },
      });
      if (own > 0) return false;
    } catch (error) {
      this.logger.warn(
        `Could not tell whether user ${userId} signed in from a new device: ${String(error)}`,
      );
      return false;
    }
    try {
      const signedOutAt = await bounded(
        this.redis.zscore(rememberedDevicesKey(userId), deviceId),
      );
      return !(
        signedOutAt !== null &&
        Number(signedOutAt) > Date.now() - REMEMBERED_DEVICE_TTL_SECONDS * 1000
      );
    } catch (error) {
      this.logger.warn(
        `Could not read the known devices of user ${userId}: ${String(error)}`,
      );
      return true;
    }
  }

  /**
   * Tell the account's other sessions about the sign-in that got
   * `accessToken`. The new session itself isn't told.
   */
  announce(
    userId: string,
    ipAddress: string | undefined,
    accessToken: string,
  ): void {
    try {
      const claims = this.jwtService.decode<{ sid?: string } | null>(
        accessToken,
      );
      const event: AuthDesktopSignInEvent = {
        userId,
        ipAddress: ipAddress || null,
        exceptSessionId: claims?.sid,
      };
      this.eventEmitter.emit(RoomEvents.AUTH_DESKTOP_SIGN_IN, event);
    } catch (error) {
      this.logger.warn(
        `Could not tell user ${userId} about a sign-in: ${String(error)}`,
      );
    }
  }

  /**
   * Keep a signing-out install known, if the session it signs out of started
   * long enough ago.
   * @param sessionStartedAt - AuthService.sessionStartedAt
   */
  async rememberDevice(
    userId: string,
    deviceId: string | null | undefined,
    sessionStartedAt: Date,
  ): Promise<void> {
    if (!deviceId) return;
    const now = Date.now();
    if (now - sessionStartedAt.getTime() < REMEMBER_AFTER_SESSION_AGE_MS) {
      return;
    }
    try {
      const key = rememberedDevicesKey(userId);
      await bounded(
        this.redis
          .multi()
          .zadd(key, now, deviceId)
          .zremrangebyscore(
            key,
            '-inf',
            now - REMEMBERED_DEVICE_TTL_SECONDS * 1000,
          )
          .zremrangebyrank(key, 0, -(REMEMBERED_DEVICE_LIMIT + 1))
          .expire(key, REMEMBERED_DEVICE_TTL_SECONDS)
          .exec(),
      );
    } catch (error) {
      this.logger.warn(
        `Could not remember a device of user ${userId}: ${String(error)}`,
      );
    }
  }

  /** Forget one signed-out install: its session was ended for the account. */
  async forgetDevice(
    userId: string,
    deviceId: string | null | undefined,
  ): Promise<void> {
    if (!deviceId) return;
    try {
      await bounded(this.redis.zrem(rememberedDevicesKey(userId), deviceId));
    } catch (error) {
      this.logger.warn(
        `Could not forget a device of user ${userId}: ${String(error)}`,
      );
    }
  }

  /** Forget every signed-out install: the other sessions were all ended. */
  async forgetDevices(userId: string): Promise<void> {
    try {
      await bounded(forgetRememberedDevices(this.redis, userId));
    } catch (error) {
      this.logger.warn(
        `Could not forget the devices of user ${userId}: ${String(error)}`,
      );
    }
  }
}
