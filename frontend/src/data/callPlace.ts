/**
 * Where a call lives: a community voice channel, or a DM group.
 *
 * The Lounge's call data (`useCallPeople`, `useCallStage`, `useDmCall`, the
 * recovery store) reads a place instead of assuming a channel, so a DM call is
 * the same data with another presence source and another identity check.
 *
 * Headless: no UI imports; `Channel` is a type only.
 */
import type { Channel } from '../types/channel.type';

export type CallPlaceRef =
  | { kind: 'channel'; channel: Pick<Channel, 'id' | 'type'> }
  | { kind: 'dm'; dmGroupId: string };

/** The key a DM place has in the recovery store (`dm:<id>`; a channel uses its id). */
export function dmPlaceKey(dmGroupId: string): string {
  return `dm:${dmGroupId}`;
}
