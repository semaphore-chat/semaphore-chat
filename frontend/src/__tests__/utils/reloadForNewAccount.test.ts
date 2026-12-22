/** What a reload for another account leaves behind: where it starts, and the old account's notifications. */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { createTestQueryClient } from '../test-utils';

const db = vi.hoisted(() => new Map<string, unknown>());
vi.mock('../../utils/swDb', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../utils/swDb')>()),
  swDbGet: async (key: string) => db.get(key) ?? null,
}));
vi.mock('../../utils/socketSingleton', () => ({ disconnectSocket: vi.fn() }));

import { reloadForNewAccount } from '../../utils/reloadForNewAccount';
import { raiseFriendRequestAlert } from '../../utils/friendRequestAlerts';

const originalLocation = window.location;
const reload = vi.fn();
const close = vi.fn();

function at(hash: string) {
  Object.defineProperty(window, 'location', {
    configurable: true,
    value: { ...originalLocation, origin: originalLocation.origin, href: originalLocation.href, hash, reload },
  });
}

describe('reloadForNewAccount', () => {
  const replaceState = vi.spyOn(window.history, 'replaceState');

  beforeEach(() => {
    db.clear();
    reload.mockReset();
    close.mockReset();
    replaceState.mockReset().mockImplementation(() => {});
    Object.defineProperty(navigator, 'serviceWorker', {
      configurable: true,
      value: { getRegistration: async () => ({ getNotifications: async () => [{ close }] }) },
    });
  });
  afterEach(() => {
    Object.defineProperty(window, 'location', { configurable: true, value: originalLocation });
    Reflect.deleteProperty(navigator, 'serviceWorker');
  });

  async function changeAccount() {
    reloadForNewAccount(createTestQueryClient(), 'ann');
    await vi.waitFor(() => expect(reload).toHaveBeenCalled());
  }

  it('starts at home, but keeps an invite link', async () => {
    at('#/community/c1');
    await changeAccount();
    expect(replaceState).toHaveBeenCalledWith(null, '', '#/');

    replaceState.mockClear();
    at('#/join/abc123');
    await changeAccount();
    expect(replaceState).not.toHaveBeenCalled();
  });

  it.each([
    ['the leaving account', 'ann', 1],
    ['nobody on record', undefined, 1],
    ['the new account already', 'bob', 0],
  ])('closes what is on screen before reloading when the subscription is for %s', async (_, owner, times) => {
    at('#/');
    if (owner) db.set('push:lastSyncedUserId', owner);
    await changeAccount();
    expect(close).toHaveBeenCalledTimes(times);
  });

  it('closes this tab\'s friend request alerts even when the subscription is the new account\'s', async () => {
    at('#/');
    db.set('push:lastSyncedUserId', 'bob');
    const mine = { tag: 'friend-request:mine', close: vi.fn() };
    const theirs = { tag: 'friend-request:theirs', close: vi.fn() };
    const registration = {
      showNotification: vi.fn(),
      getNotifications: async () => [mine, theirs],
    };
    Object.defineProperty(navigator, 'serviceWorker', {
      configurable: true,
      value: { getRegistration: async () => registration },
    });
    await raiseFriendRequestAlert({ friendshipId: 'mine', senderId: 'u', name: 'Mira', onClick: () => {} });

    await changeAccount();

    expect(mine.close).toHaveBeenCalled();
    expect(theirs.close).not.toHaveBeenCalled();
  });
});
