import { e2ee } from '@semaphore-chat/shared';
import { buildRecipe } from '../../../shared/fixtures/e2ee/vectorBuilder';

const recipe = {
  user: '000102030405060708090a0b0c0d0e0f',
  generation: 7,
  devices: [{ seed: '11'.repeat(32) }, { seed: '22'.repeat(32) }],
  steps: [
    { op: 'first' as const, device: 0, seal: '33'.repeat(32) },
    {
      op: 'add' as const,
      signer: 0,
      subject: 1,
      seal: '44'.repeat(32),
      role: 1,
    },
  ],
};

/** The recipe's user; the builder's own id type is the source's, not the package's. */
const userId = (): e2ee.UserId => {
  const id = e2ee.userIdFromBytes(
    new Uint8Array(Buffer.from(recipe.user, 'hex')),
  );
  if (id === null) throw new Error('bad user');
  return id;
};

function good(result: e2ee.ListReadResult): e2ee.DeviceList {
  if ('outcome' in result) throw new Error(result.reason);
  return result;
}

describe('e2ee device list memory', () => {
  // A Buffer, as the database hands out: its slice() shares the memory.
  it('keeps what it checked when the given bytes change', async () => {
    const built = await buildRecipe(recipe);
    const bytes = Buffer.from(built.bytes);
    const user = Buffer.from(built.user);
    const reading = e2ee.readList(user as unknown as e2ee.UserId, bytes);
    user.fill(0);
    bytes.fill(0);
    const list = good(await reading);

    expect(e2ee.bytesToHex(list.bytes)).toBe(e2ee.bytesToHex(built.bytes));
    expect(e2ee.bytesToHex(list.user)).toBe(recipe.user);
    expect(list.active.map(({ seal }) => e2ee.bytesToHex(seal))).toEqual([
      recipe.steps[0].seal,
      recipe.steps[1].seal,
    ]);
  });

  it('checks a signature as it was given', async () => {
    const built = await buildRecipe(recipe);
    const [entry] = built.entries;
    const message = e2ee.concat(built.user, entry.subarray(0, -64));
    const signature = Buffer.from(entry.subarray(-64));
    const rightByte = signature[5];
    signature[5] ^= 1;
    const checking = e2ee.verifySignature(
      entry.slice(110, 142),
      'list entry',
      message,
      signature,
    );
    signature[5] = rightByte;
    await expect(checking).resolves.toMatchObject({ ok: false });
  });

  it('continues with bytes of its own', async () => {
    const built = await buildRecipe(recipe);
    const first = built.entries[0].length;
    const list = good(
      await e2ee.readList(userId(), built.bytes.slice(0, first)),
    );
    const more = Buffer.from(built.bytes.subarray(first));
    const continuing = e2ee.continueList(list, more);
    more.fill(0);
    expect(good(await continuing).head.number).toBe(2);
    expect(list.head.number).toBe(1);
  });

  it('takes only bytes, and only lists it made', async () => {
    const built = await buildRecipe(recipe);
    const list = good(await e2ee.readList(userId(), built.bytes));
    const copy = { ...list };
    await expect(
      e2ee.readList(userId(), built.bytes.buffer as unknown as Uint8Array),
    ).rejects.toThrow(TypeError);
    await expect(e2ee.continueList(copy, built.bytes)).rejects.toThrow(
      TypeError,
    );
    expect(() => e2ee.compareLists(list, copy)).toThrow(TypeError);
    expect(() => e2ee.compareLists(copy, list)).toThrow(TypeError);
    expect(Object.isFrozen(list.active)).toBe(true);
    expect(Object.isFrozen(list.entries)).toBe(true);
  });
});
