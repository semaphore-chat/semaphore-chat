import { removeCommunityMemberData } from './member-removal.util';
import { createMockDatabase } from '@/test-utils';

describe('removeCommunityMemberData', () => {
  it('locks the user row (key share) and the membership row (for update), in that order, before deleting anything', async () => {
    const tx = createMockDatabase();
    const order: string[] = [];
    tx.$queryRaw.mockImplementation((strings: TemplateStringsArray) => {
      order.push(`lock:${strings.join('?')}`);
      return Promise.resolve([]);
    });
    tx.channelMembership.deleteMany.mockImplementation(() => {
      order.push('delete channel memberships');
      return Promise.resolve({ count: 0 });
    });
    tx.membership.delete.mockImplementation(() => {
      order.push('delete membership');
      return Promise.resolve({});
    });

    await removeCommunityMemberData(tx as any, 'user-1', 'community-1');

    // Lock order: the user (key share), then the membership
    expect(order[0]).toContain('"User"');
    expect(order[0]).toContain('FOR KEY SHARE');
    expect(order[1]).toContain('"Membership"');
    expect(order[1]).toContain('FOR UPDATE');
    expect(order.slice(2)).toEqual([
      'delete channel memberships',
      'delete membership',
    ]);
    expect(tx.$queryRaw.mock.calls[0].slice(1)).toEqual(['user-1']);
    expect(tx.$queryRaw.mock.calls[1].slice(1)).toEqual([
      'user-1',
      'community-1',
    ]);
  });
});
