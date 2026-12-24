import { describe, it, expect } from 'vitest';
import {
  getMessagePreview,
  getNotificationAuthorName,
} from '../../utils/notificationHelpers';
import { NotificationType } from '../../types/notification.type';
import type { Notification } from '../../types/notification.type';

function createNotification(overrides: Partial<Notification> = {}): Notification {
  return {
    id: 'notif-1',
    userId: 'user-1',
    type: NotificationType.CHANNEL_MESSAGE,
    messageId: null,
    channelId: null,
    directMessageGroupId: null,
    authorId: 'author-1',
    read: false,
    dismissed: false,
    createdAt: new Date().toISOString(),
    ...overrides,
  };
}

describe('getNotificationAuthorName', () => {
  it('prefers the display name', () => {
    const notification = createNotification({
      author: { id: 'a1', username: 'priya_d', displayName: 'Priya Diallo' },
    });
    expect(getNotificationAuthorName(notification)).toBe('Priya Diallo');
  });

  it('falls back to the username when there is no display name', () => {
    const notification = createNotification({
      author: { id: 'a1', username: 'priya_d', displayName: null },
    });
    expect(getNotificationAuthorName(notification)).toBe('priya_d');
  });

  it('falls back to "Someone" when there is no author', () => {
    expect(getNotificationAuthorName(createNotification())).toBe('Someone');
  });
});

describe('getMessagePreview', () => {
  it('extracts PLAINTEXT span text', () => {
    const notification = createNotification({
      message: {
        id: 'm1',
        spans: [
          { type: 'PLAINTEXT', text: 'Hello ' },
          { type: 'MENTION', text: undefined, userId: 'u1' },
          { type: 'PLAINTEXT', text: 'world' },
        ],
      },
    });
    expect(getMessagePreview(notification)).toBe('Hello world');
  });

  it('truncates text longer than 100 characters', () => {
    const longText = 'a'.repeat(150);
    const notification = createNotification({
      message: { id: 'm1', spans: [{ type: 'PLAINTEXT', text: longText }] },
    });
    const result = getMessagePreview(notification);
    expect(result).toBe('a'.repeat(100) + '...');
    expect(result.length).toBe(103);
  });

  it('returns empty string for empty spans array', () => {
    const notification = createNotification({
      message: { id: 'm1', spans: [] },
    });
    expect(getMessagePreview(notification)).toBe('');
  });

  it('returns empty string when there is no message', () => {
    const notification = createNotification();
    expect(getMessagePreview(notification)).toBe('');
  });
});
