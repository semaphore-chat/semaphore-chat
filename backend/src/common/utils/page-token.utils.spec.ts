import { afterPageKey, readPageToken } from './page-token.utils';

describe('page tokens', () => {
  const db = { message: { findUnique: jest.fn().mockResolvedValue(null) } };

  it.each([
    ['desc', 'lte', 'lt'],
    ['asc', 'gte', 'gt'],
  ] as const)('bounds sentAt for %s pages', (order, bound, beyond) => {
    const key = { sentAt: new Date(0), id: 'm' };
    expect(afterPageKey(key, order)).toEqual({
      sentAt: { [bound]: key.sentAt },
      OR: [
        { sentAt: { [beyond]: key.sentAt } },
        { sentAt: key.sentAt, id: { [beyond]: 'm' } },
      ],
    });
  });

  it('treats a number too long for a date as any other unknown token', async () => {
    await expect(readPageToken(db, `${'9'.repeat(15)}_m`)).resolves.toBeNull();
  });

  it('reads the longest number it accepts as a valid date', async () => {
    const key = await readPageToken(db, `${'9'.repeat(14)}_m`);
    expect(() => key!.sentAt.toISOString()).not.toThrow();
  });
});
