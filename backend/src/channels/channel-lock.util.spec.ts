import {
  lockMembershipForRemoval,
  lockMembershipShared,
} from './channel-lock.util';

describe('lockMembershipShared', () => {
  const tx = (...answers: unknown[][]) => {
    const queryRaw = jest.fn();
    for (const a of answers) queryRaw.mockResolvedValueOnce(a);
    return { $queryRaw: queryRaw } as any;
  };
  const sql = (client: any) =>
    client.$queryRaw.mock.calls.map((c: any) => c[0].join('?'));

  it('locks the User row (key share) before the Membership row (shared)', async () => {
    const client = tx([{ id: 'u' }], [{ id: 'm' }]);

    await expect(lockMembershipShared(client, 'u', 'c')).resolves.toBe(true);

    const [first, second] = sql(client);
    expect(first).toContain('"User"');
    expect(first).toContain('FOR KEY SHARE');
    expect(second).toContain('"Membership"');
    expect(second).toContain('FOR SHARE');
  });

  it('answers false without touching the membership when the user is gone', async () => {
    const client = tx([]);

    await expect(lockMembershipShared(client, 'u', 'c')).resolves.toBe(false);
    expect(client.$queryRaw).toHaveBeenCalledTimes(1);
  });

  it('answers false when the membership is gone', async () => {
    const client = tx([{ id: 'u' }], []);

    await expect(lockMembershipShared(client, 'u', 'c')).resolves.toBe(false);
  });
});

describe('lockMembershipForRemoval', () => {
  it('locks the User row (key share) before the Membership row (for update)', async () => {
    const client = { $queryRaw: jest.fn().mockResolvedValue([]) } as any;

    await lockMembershipForRemoval(client, 'u', 'c');

    const sql = client.$queryRaw.mock.calls.map((c: any) => c[0].join('?'));
    expect(sql).toHaveLength(2);
    expect(sql[0]).toContain('"User"');
    expect(sql[0]).toContain('FOR KEY SHARE');
    expect(sql[1]).toContain('"Membership"');
    expect(sql[1]).toContain('FOR UPDATE');
  });
});
