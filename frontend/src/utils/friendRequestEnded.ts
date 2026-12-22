/**
 * Friend requests this browser has seen end (accepted, declined or cancelled). An alert for one that arrives
 * afterwards is dropped (wire contract, "Push payloads"). The list is also kept in IndexedDB, where the service
 * worker reads it for a push that is delivered late. Ids are never reused, so nothing here needs to expire.
 */
import { swDbGet, swDbSet, SW_DB_KEYS } from './swDb';

export const ENDED_FRIEND_REQUESTS_KEPT = 50;

let ended: string[] = [];
/** Writes one after another, so two ids ending at once are both stored. */
let writes: Promise<void> = Promise.resolve();

const withId = (ids: string[], id: string) => [...ids.filter((other) => other !== id), id].slice(-ENDED_FRIEND_REQUESTS_KEPT);

export function rememberEndedFriendRequest(friendshipId: string): void {
  ended = withId(ended, friendshipId);
  writes = writes.then(async () => {
    const stored = (await swDbGet<string[]>(SW_DB_KEYS.endedFriendRequests)) ?? [];
    await swDbSet(SW_DB_KEYS.endedFriendRequests, withId(stored, friendshipId));
  });
}

export function hasFriendRequestEnded(friendshipId: string): boolean {
  return ended.includes(friendshipId);
}
