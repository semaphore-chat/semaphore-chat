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

/** How long a signed-out install stays known to its account. */
export const REMEMBERED_DEVICE_TTL_SECONDS = 180 * 24 * 60 * 60;

export function rememberedDevicesKey(userId: string): string {
  return `auth:remembered-devices:${userId}`;
}

/**
 * The "signed in on another device" notice for a sign-in by password or at
 * the provider from a device that is new to the account. A device is known
 * while the account has a session of it, or after it signed out
 * (rememberDevice). Nothing here ever fails a sign-in or a sign-out.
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
   * (as on its first sign-in). A client without a device id is always new.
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
      return !(await this.redis.sismember(
        rememberedDevicesKey(userId),
        deviceId,
      ));
    } catch (error) {
      this.logger.warn(
        `Could not tell whether user ${userId} signed in from a new device: ${String(error)}`,
      );
      return false;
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

  /** Keep a signing-out install known. */
  async rememberDevice(
    userId: string,
    deviceId: string | null | undefined,
  ): Promise<void> {
    if (!deviceId) return;
    try {
      const key = rememberedDevicesKey(userId);
      await this.redis.sadd(key, deviceId);
      await this.redis.expire(key, REMEMBERED_DEVICE_TTL_SECONDS);
    } catch (error) {
      this.logger.warn(
        `Could not remember a device of user ${userId}: ${String(error)}`,
      );
    }
  }
}
