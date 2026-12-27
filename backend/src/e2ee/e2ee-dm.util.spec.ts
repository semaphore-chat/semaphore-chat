import { e2ee } from '@semaphore-chat/shared';
import { newestRecord } from './e2ee-dm.util';

describe('newestRecord', () => {
  const tx = (row: unknown) => ({
    dmEncryptionChange: {
      findFirst: jest.fn().mockResolvedValue(row),
    },
  });

  it('reads the highest record number of the DM', async () => {
    const hash = new Uint8Array(32).fill(7);
    const client = tx({ number: BigInt(3), hash });
    const record = await newestRecord(client as never, 'dm-1');
    expect(record).toEqual({ number: 3, hash });
    expect(client.dmEncryptionChange.findFirst).toHaveBeenCalledWith({
      where: { directMessageGroupId: 'dm-1' },
      orderBy: { number: 'desc' },
      select: { number: true, hash: true },
    });
  });

  it('answers null when the DM has no record', async () => {
    const client = tx(null);
    await expect(newestRecord(client as never, 'dm-1')).resolves.toBeNull();
  });

  it('refuses a stored hash that is not 32 bytes', async () => {
    const client = tx({ number: 1n, hash: new Uint8Array(31) });
    await expect(newestRecord(client as never, 'dm-1')).rejects.toThrow(
      'Stored DM record hash is not 32 bytes',
    );
    expect(e2ee.hashFromBytes(new Uint8Array(32))).not.toBeNull();
  });
});
