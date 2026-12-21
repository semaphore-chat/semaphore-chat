/**
 * Presence as the data layer reads it: online, away (online and idle) or offline. The kit's Avatar already draws
 * `away` (the amber dot with a bar); the screens pass these values straight through.
 *
 * The server's bulk and community presence payloads carry `idleUserIds`, a subset of the online ids; `idleUserIds`
 * is absent from an older server and then nobody is idle. The single-user payload carries `status`; absent means
 * online when `isOnline` is true. The presence handlers patch these caches in place.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useQuery } from '@tanstack/react-query';
import { presenceControllerGetUserPresenceOptions } from '../api-client/@tanstack/react-query.gen';

/** The presence states a person can have (a subset of the kit's `Presence`). */
export type UserPresence = 'online' | 'away' | 'offline';

/** Map online and idle to presence: an idle person is away while still online; offline is offline. */
export function presenceOf(online: boolean, idle: boolean): UserPresence {
  if (!online) return 'offline';
  return idle ? 'away' : 'online';
}

/** The word for a presence as text (Discord's word for away is idle): "online", "idle" or "offline". */
export function presenceWord(presence: UserPresence): string {
  return presence === 'away' ? 'idle' : presence;
}

/** The presence payload shapes the data layer reads (`idleUserIds` may be absent on an older server). */
export interface PresencePayload {
  presence?: Readonly<Record<string, boolean>>;
  idleUserIds?: readonly string[];
}

/** One person's presence from a bulk/multi presence payload (a missing idle list means nobody is idle). */
export function bulkPresenceOf(data: PresencePayload | undefined, userId: string): UserPresence {
  const online = data?.presence?.[userId] === true;
  return presenceOf(online, data?.idleUserIds?.includes(userId) === true);
}

/** Whether one person is idle in a bulk/community presence payload (a missing idle list means no). */
export function isIdleIn(data: { idleUserIds?: readonly string[] } | undefined, userId: string): boolean {
  return data?.idleUserIds?.includes(userId) === true;
}

/** One person's presence from the single-user presence payload (a missing `status` is an older server: online iff `isOnline`). */
export function userPresenceOf(
  data: { isOnline?: boolean; status?: string } | undefined,
): UserPresence | undefined {
  if (!data) return undefined;
  const online = data.status === undefined ? data.isOnline === true : data.status !== 'offline';
  return presenceOf(online, data.status === 'idle');
}

/** One person's presence, live from the single-user presence cache; undefined until answered. */
export function useUserPresence(userId: string, enabled: boolean): UserPresence | undefined {
  const query = useQuery({
    ...presenceControllerGetUserPresenceOptions({ path: { userId } }),
    enabled: enabled && userId !== '',
    staleTime: 60_000,
  });
  return userPresenceOf(query.data);
}
