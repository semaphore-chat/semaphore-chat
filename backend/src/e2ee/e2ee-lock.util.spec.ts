import {
  lockDirectMessageForE2ee,
  lockE2eeUsersAndLists,
  lockNewestE2eeList,
  lockUserForE2ee,
} from './e2ee-lock.util';

describe('E2EE list locks', () => {
  const tx = (...answers: unknown[][]) => {
    const queryRaw = jest.fn();
    for (const answer of answers) queryRaw.mockResolvedValueOnce(answer);
    return { $queryRaw: queryRaw } as never;
  };

  const sql = (client: { $queryRaw: jest.Mock }) =>
    client.$queryRaw.mock.calls.map((call: unknown[]) => String(call[0]));

  it('locks the User row (no key update) before the newest list row (for update)', async () => {
    const client = tx([{ id: 'user-1' }], [{ id: 'list-1' }]);
    await expect(lockUserForE2ee(client, 'user-1')).resolves.toBe(true);
    await expect(lockNewestE2eeList(client, 'user-1')).resolves.toEqual({
      id: 'list-1',
    });
    const [userSql, listSql] = sql(client);
    expect(userSql).toContain('"User"');
    expect(userSql).toContain('FOR NO KEY UPDATE');
    expect(listSql).toContain('"E2eeDeviceList"');
    expect(listSql).toContain('ORDER BY "generation" DESC');
    expect(listSql).toContain('FOR UPDATE');
  });

  it('answers false for a missing user and null for no list', async () => {
    const client = tx([], []);
    await expect(lockUserForE2ee(client, 'user-1')).resolves.toBe(false);
    await expect(lockNewestE2eeList(client, 'user-1')).resolves.toBeNull();
  });

  it('locks the DM row shared before the people and their lists', async () => {
    const client = tx([{ id: 'dm-1' }]);
    await expect(lockDirectMessageForE2ee(client, 'dm-1')).resolves.toBe(true);
    expect(sql(client)[0]).toContain('"DirectMessageGroup"');
    expect(sql(client)[0]).toContain('FOR SHARE');
  });

  it('locks user rows in id order, then list rows in id order', async () => {
    const client = tx(
      [{ id: 'user-a' }],
      [{ id: 'user-b' }],
      [{ id: 'list-a', userId: 'user-a' }],
      [{ id: 'list-b', userId: 'user-b' }],
    );
    const lists = await lockE2eeUsersAndLists(client, ['user-b', 'user-a']);
    expect(lists?.get('user-a')).toEqual({ id: 'list-a', userId: 'user-a' });
    expect(lists?.get('user-b')).toEqual({ id: 'list-b', userId: 'user-b' });
    const calls = sql(client);
    const mock = client as unknown as { $queryRaw: jest.Mock };
    const param = (index: number) => mock.$queryRaw.mock.calls[index][1];
    expect(calls[0]).toContain('"User"');
    expect(param(0)).toBe('user-a');
    expect(calls[1]).toContain('"User"');
    expect(param(1)).toBe('user-b');
    expect(calls[2]).toContain('"E2eeDeviceList"');
    expect(param(2)).toBe('user-a');
    expect(calls[3]).toContain('"E2eeDeviceList"');
    expect(param(3)).toBe('user-b');
  });

  it('stops before the list rows when a user row is gone', async () => {
    const client = tx([{ id: 'user-a' }], []);
    await expect(
      lockE2eeUsersAndLists(client, ['user-a', 'user-b']),
    ).resolves.toBeNull();
    expect(sql(client)).toHaveLength(2);
  });
});
