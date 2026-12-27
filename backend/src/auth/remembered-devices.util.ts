/**
 * The installs an account knows after they signed out (SignInNoticeService):
 * a sorted set of device ids scored by the time they signed out. Plain
 * functions, so the server command (scripts/semaphore-admin.ts), which runs
 * without the application, forgets them too.
 */
import type Redis from 'ioredis';

/** How long a signed-out install stays known to its account. */
export const REMEMBERED_DEVICE_TTL_SECONDS = 180 * 24 * 60 * 60;
/** How many an account keeps: the ones that signed out last. */
export const REMEMBERED_DEVICE_LIMIT = 50;

export function rememberedDevicesKey(userId: string): string {
  return `auth:signed-out-devices:${userId}`;
}

/** Forget every signed-out install of an account. */
export async function forgetRememberedDevices(
  redis: Redis,
  userId: string,
): Promise<void> {
  await redis.del(rememberedDevicesKey(userId));
}
