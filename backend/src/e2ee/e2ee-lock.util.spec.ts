import { lockNewestE2eeList, lockUserForE2ee } from './e2ee-lock.util';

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
});
