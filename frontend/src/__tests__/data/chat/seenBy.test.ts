import { describe, expect, it } from 'vitest';
import { toSeenBy } from '../../../data/chat/seenBy';

const sent = '2026-01-01T12:00:00.000Z';
const at = (minute: number) => `2026-01-01T12:${String(minute).padStart(2, '0')}:00.000Z`;
const member = (id: string, displayName: string | null = null) => ({
  id: `m-${id}`,
  userId: id,
  joinedAt: sent,
  user: { id, username: id, displayName, avatarUrl: null, status: null },
});
const members = ['me', 'ava', 'ben', 'cy', 'dee'].map((id) => member(id));
const message = { id: 'msg-1', sentAt: sent };
const read = (userId: string, lastReadAt: string) => ({ userId, lastReadAt });

describe('toSeenBy', () => {
  it('is null until someone has read up to the message', () => {
    expect(toSeenBy(message, [], members, 'me')).toBeNull();
    expect(toSeenBy(message, [read('ava', '2026-01-01T11:59:00.000Z')], members, 'me')).toBeNull();
  });

  it('counts a watermark at the sent time, and never your own', () => {
    expect(toSeenBy(message, [read('me', at(5))], members, 'me')).toBeNull();
    expect(toSeenBy(message, [read('ava', sent), read('me', at(5))], members, 'me')).toMatchObject({
      messageId: 'msg-1',
      names: 'Seen by ava',
      more: null,
      title: 'Seen by ava',
      total: 1,
    });
  });

  it('names two on the line, earliest reader first, with the rest as +N', () => {
    const seen = toSeenBy(message, [read('cy', at(9)), read('ben', at(2)), read('dee', at(5)), read('ava', at(1))], members, 'me');
    expect(seen).toMatchObject({ names: 'Seen by ava, ben', more: '+2', title: 'Seen by 4', total: 4 });
    expect(seen?.readers.map((reader) => reader.name)).toEqual(['ava', 'ben', 'dee', 'cy']);
  });

  it('uses the display name, and counts a reader who is no longer a member without naming them', () => {
    const seen = toSeenBy(message, [read('gone', at(1)), read('ava', at(2))], [member('ava', 'Ava Lee')], 'me');
    expect(seen).toMatchObject({ names: 'Seen by Ava Lee', more: '+1', title: 'Seen by 2' });
    expect(toSeenBy(message, [read('gone', at(1))], members, 'me')).toBeNull();
  });

  it('lists at most 15', () => {
    const many = Array.from({ length: 20 }, (_, i) => `p${i}`);
    const seen = toSeenBy(message, many.map((id) => read(id, at(1))), many.map((id) => member(id)), 'me');
    expect(seen?.readers).toHaveLength(15);
    expect(seen).toMatchObject({ total: 20, more: '+18' });
  });
});
