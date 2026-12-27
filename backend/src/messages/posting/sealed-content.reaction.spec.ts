import { randomBytes, randomUUID } from 'crypto';
import { e2ee } from '@semaphore-chat/shared';
import {
  createDevice,
  createHeader,
  createSealedMessage,
  createSealedReaction,
  TestListBuilder,
} from '../../../test/helpers/e2ee-list';
import { MAX_SEALED_REACTION_BYTES } from '../sealed.constants';
import { readSealedReaction } from './sealed-content';

const ALICE = '11111111-1111-4111-8111-111111111111';
const BOB = '22222222-2222-4222-8222-222222222222';
const DM = '44444444-4444-4444-8444-444444444444';
const MESSAGE = '77777777-7777-4777-8777-777777777777';

describe('sealed reaction outer checks', () => {
  const alice = createDevice();
  const bob = createDevice();
  const aliceList = new TestListBuilder(ALICE, 100).first(alice).build();
  const bobList = new TestListBuilder(BOB, 100).first(bob).build();
  const header = createHeader(alice, {
    dm: DM,
    user: ALICE,
    record: { number: 1, hash: new Uint8Array(32).fill(5) },
    members: [
      { user: ALICE, head: aliceList.head },
      { user: BOB, head: bobList.head },
    ],
  });

  const bytes = (
    over: {
      messageId?: string;
      dm?: string;
      user?: string;
      revision?: number;
      emoji?: string[];
    } = {},
  ) =>
    createSealedReaction({
      messageId: over.messageId ?? MESSAGE,
      dm: over.dm ?? DM,
      user: over.user ?? ALICE,
      writer: alice,
      header,
      revision: over.revision ?? 0,
      emoji: over.emoji ?? ['👍'],
      nonce: randomBytes(12),
    });

  const expected = (revision = 0) => ({
    dmId: DM,
    messageId: MESSAGE,
    authorId: ALICE,
    revision,
  });

  it('reads a reactions message for its row and revision', () => {
    const made = bytes({ revision: 2 });
    const read = readSealedReaction(made, expected(2));
    expect(read).toMatchObject({
      kind: 'ok',
      reaction: { kind: 'reactions', revision: 2, chat: e2ee.uuidToBytes(DM) },
    });
    for (const revision of [0, 1, 3]) {
      expect(readSealedReaction(bytes({ revision }), expected(2))).toEqual({
        kind: 'stale',
      });
    }
  });

  it('refuses another kind, chat, message, author, version or size', () => {
    const messageBytes = createSealedMessage({
      id: MESSAGE,
      dm: DM,
      user: ALICE,
      writer: alice,
      header,
      revision: 0,
      body: { spans: [{ type: 'PLAINTEXT', text: 'x' }] },
    });
    const damaged = [
      messageBytes,
      bytes({ dm: randomUUID() }),
      bytes({ messageId: randomUUID() }),
      bytes({ user: BOB }),
      bytes().slice(0, 10),
    ];
    for (const candidate of damaged) {
      expect(() => readSealedReaction(candidate, expected(0))).toThrow(
        'This encrypted message is damaged',
      );
    }
    const tooNew = Uint8Array.from(bytes());
    tooNew[0] = 2;
    expect(() => readSealedReaction(tooNew, expected(0))).toThrow(
      'This message uses a newer version of the format',
    );
    const tooBig = new Uint8Array(MAX_SEALED_REACTION_BYTES + 1);
    expect(() => readSealedReaction(tooBig, expected(0))).toThrow(
      'This encrypted message is damaged',
    );
  });
});
