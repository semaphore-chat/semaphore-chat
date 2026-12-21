import { describe, expect, it } from 'vitest';
import { bulkPresenceOf, isIdleIn, presenceOf, presenceWord, userPresenceOf } from '../../data/presence';

describe('presenceOf', () => {
  it('maps online and idle to online, away or offline (idle only matters while online)', () => {
    expect(presenceOf(true, false)).toBe('online');
    expect(presenceOf(true, true)).toBe('away');
    expect(presenceOf(false, false)).toBe('offline');
    expect(presenceOf(false, true)).toBe('offline');
  });
});

describe('bulkPresenceOf and isIdleIn', () => {
  it('reads idleUserIds for one user, treating a missing list as nobody idle', () => {
    expect(bulkPresenceOf(undefined, 'u1')).toBe('offline');
    expect(bulkPresenceOf({ presence: { u1: true } }, 'u1')).toBe('online');
    expect(bulkPresenceOf({ presence: { u1: true }, idleUserIds: ['u1'] }, 'u1')).toBe('away');
    expect(bulkPresenceOf({ presence: { u1: true }, idleUserIds: ['u2'] }, 'u1')).toBe('online');
    expect(bulkPresenceOf({ presence: { u1: false }, idleUserIds: ['u1'] }, 'u1')).toBe('offline');
    expect(isIdleIn(undefined, 'u1')).toBe(false);
    expect(isIdleIn({ idleUserIds: ['u1'] }, 'u1')).toBe(true);
  });
});

describe('userPresenceOf', () => {
  it('reads status, and an old server without status means online iff isOnline', () => {
    expect(userPresenceOf(undefined)).toBeUndefined();
    expect(userPresenceOf({ isOnline: true })).toBe('online');
    expect(userPresenceOf({ isOnline: false })).toBe('offline');
    expect(userPresenceOf({ isOnline: true, status: 'online' })).toBe('online');
    expect(userPresenceOf({ isOnline: true, status: 'idle' })).toBe('away');
    expect(userPresenceOf({ isOnline: false, status: 'offline' })).toBe('offline');
  });
});

describe('presenceWord', () => {
  it('says idle for away, and the state otherwise', () => {
    expect(presenceWord('away')).toBe('idle');
    expect(presenceWord('online')).toBe('online');
    expect(presenceWord('offline')).toBe('offline');
  });
});
