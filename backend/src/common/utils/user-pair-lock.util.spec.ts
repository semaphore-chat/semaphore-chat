import { lockUserPair, userPairLockKey } from './user-pair-lock.util';

describe('userPairLockKey', () => {
  it('is the same in either order', () => {
    expect(userPairLockKey('b-user', 'a-user')).toBe('user-pair:a-user:b-user');
    expect(userPairLockKey('a-user', 'b-user')).toBe('user-pair:a-user:b-user');
  });

  it('differs between pairs', () => {
    expect(userPairLockKey('a', 'b')).not.toBe(userPairLockKey('a', 'c'));
  });
});

describe('lockUserPair', () => {
  it('takes a transaction advisory lock on the sorted pair', async () => {
    const tx = { $executeRaw: jest.fn().mockResolvedValue(1) };
    await lockUserPair(tx as never, 'zed', 'amy');
    const [strings, key] = tx.$executeRaw.mock.calls[0] as [
      TemplateStringsArray,
      string,
    ];
    expect(strings.join('?')).toContain(
      'pg_advisory_xact_lock(hashtextextended(',
    );
    expect(key).toBe('user-pair:amy:zed');
  });
});
