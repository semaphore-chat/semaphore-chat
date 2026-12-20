import { removeCommunityMemberData } from './member-removal.util';
import { createMockDatabase } from '@/test-utils';

describe('removeCommunityMemberData', () => {
  it('locks the membership row FOR UPDATE before deleting anything', async () => {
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

    expect(order[0]).toContain('"Membership"');
    expect(order[0]).toContain('FOR UPDATE');
    expect(order.slice(1)).toEqual([
      'delete channel memberships',
      'delete membership',
    ]);
    expect(tx.$queryRaw.mock.calls[0].slice(1)).toEqual([
      'user-1',
      'community-1',
    ]);
  });
});
