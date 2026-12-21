/**
 * The Friends page's pure parts (the Friends mock-up, lounge-canvas `Friends*.dc.html`): the tabs' words, each tab's
 * empty state, a friend row's second line, and the header's summary. Tests and stories share them.
 */
import type { IconName } from '../../../../kit';
import type { Friend, FriendsTab } from '../../../../data/friends';
import { seenLine } from '../memberLines';

export const TAB_LABEL: Record<FriendsTab, string> = { online: 'Online', all: 'All', pending: 'Pending', blocked: 'Blocked' };

/** The filter field's placeholder on each tab. */
export const FILTER_PLACEHOLDER: Record<FriendsTab, string> = {
  online: 'Search friends',
  all: 'Search friends',
  pending: 'Search requests',
  blocked: 'Search blocked people',
};

export interface EmptyState {
  icon: IconName;
  title: string;
  body: string;
  /** All's empty state offers Add friend. */
  addFriend?: boolean;
}

export const EMPTY: Record<FriendsTab, EmptyState> = {
  online: { icon: 'Smile', title: 'No friends online', body: "Nobody's around right now. Friends show up here when they come online." },
  all: {
    icon: 'Users',
    title: 'No friends yet',
    body: "Add someone by their username and they'll show up here once they accept.",
    addFriend: true,
  },
  pending: { icon: 'Timer', title: 'No pending requests', body: 'Requests you send and receive wait here until someone answers.' },
  blocked: { icon: 'Ban', title: "You haven't blocked anyone", body: 'People you block show up here. You can unblock them at any time.' },
};

export const ADD_FRIEND_LEAD = 'Search for people by username. They get a request and can accept or decline.';

/** The line under a friend's name: what they said, else Idle or Online, else when they were last seen. Pure. */
export function friendLine(friend: Friend, now: number): string {
  if (friend.statusText !== null) return friend.statusText;
  if (friend.presence === 'away') return 'Idle';
  if (friend.online) return 'Online';
  return (friend.lastSeen !== null ? seenLine(friend.lastSeen, now) : null) ?? 'Offline';
}

/** "7 online · 2 requests": the phone header's line. Pure. */
export function friendsSummary(online: number, incoming: number): string {
  const parts = [`${online} online`];
  if (incoming > 0) parts.push(incoming === 1 ? '1 request' : `${incoming} requests`);
  return parts.join(' · ');
}

/** "5 people on moss.social". Pure. */
export function peopleOn(count: number, instance: string): string {
  return `${count === 1 ? '1 person' : `${count} people`} on ${instance}`;
}

/** "1 friend request", "2 friend requests": the inbox entry's badge, for its name. Pure. */
export function requestsLabel(count: number): string {
  return count === 1 ? '1 friend request' : `${count} friend requests`;
}
