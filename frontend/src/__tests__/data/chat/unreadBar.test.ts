import { describe, expect, it } from 'vitest';
import { unreadBarLabel, unreadBarShown, type UnreadBarState } from '../../../data/chat/unreadBar';

const above: UnreadBarState = { count: 12, lastReadIndex: 3, length: 25, position: 'above', seen: false };

describe('unreadBarShown', () => {
  it('shows while the divider is above the view', () => {
    expect(unreadBarShown(above)).toBe(true);
  });

  it('shows when the last read message is not loaded, whatever the list said', () => {
    expect(unreadBarShown({ ...above, lastReadIndex: -1, position: null })).toBe(true);
  });

  it.each([
    ['nothing unread', { count: 0 }],
    ['no messages yet', { length: 0, lastReadIndex: -1 }],
    ['before the list has said where the divider is', { position: null }],
    ['the divider is on screen', { position: 'visible' as const }],
    ['the divider is below the view', { position: 'below' as const }],
    ['the divider has been on screen', { seen: true }],
    ['the last read message is the last loaded one', { lastReadIndex: 24 }],
  ])('is hidden: %s', (_name, change) => {
    expect(unreadBarShown({ ...above, ...change })).toBe(false);
  });
});

describe('unreadBarLabel', () => {
  const now = new Date(2026, 8, 18, 20, 30);

  it.each([
    [1, new Date(2026, 8, 18, 15, 42), '1 new message since 3:42 PM'],
    [12, new Date(2026, 8, 17, 15, 42), '12 new messages since Yesterday'],
    [12, new Date(2026, 8, 15, 15, 42), '12 new messages since Sep 15'],
    [12, new Date(2025, 7, 14, 15, 42), '12 new messages since Aug 14, 2025'],
  ])('says %i since %s', (count, since, expected) => {
    expect(unreadBarLabel(count, since.toISOString(), now, 'en-US')).toBe(expected);
  });

  it('leaves the time out when the first unread message is not loaded', () => {
    expect(unreadBarLabel(40)).toBe('40 new messages');
  });
});
