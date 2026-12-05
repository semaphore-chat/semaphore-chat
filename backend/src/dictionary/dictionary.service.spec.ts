import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { BadRequestException } from '@nestjs/common';
import { Prisma } from '@prisma/client';
import { DictionaryService, DICTIONARY_LIMIT } from './dictionary.service';
import { DatabaseService } from '@/database/database.service';

type Tx = {
  $queryRaw: jest.Mock;
  userDictionaryWord: {
    findUnique: jest.Mock;
    count: jest.Mock;
    create: jest.Mock;
  };
};

describe('DictionaryService', () => {
  let service: DictionaryService;
  let db: Mocked<DatabaseService>;
  let tx: Tx;
  let findMany: jest.Mock;
  let deleteMany: jest.Mock;

  beforeEach(async () => {
    const { unit, unitRef } =
      await TestBed.solitary(DictionaryService).compile();
    service = unit;
    db = unitRef.get(DatabaseService);

    findMany = jest.fn().mockResolvedValue([{ word: 'dropbear' }]);
    deleteMany = jest.fn().mockResolvedValue({ count: 1 });
    tx = {
      $queryRaw: jest.fn().mockResolvedValue([]),
      userDictionaryWord: {
        findUnique: jest.fn().mockResolvedValue(null),
        count: jest.fn().mockResolvedValue(0),
        create: jest.fn().mockResolvedValue({}),
      },
    };
    Object.assign(db, {
      userDictionaryWord: { findMany, deleteMany },
      $transaction: jest.fn((fn: (client: Tx) => Promise<unknown>) => fn(tx)),
    });
  });

  it("lists only the user's words, sorted, with the limit", async () => {
    await expect(service.getWords('user-1')).resolves.toEqual({
      words: ['dropbear'],
      limit: DICTIONARY_LIMIT,
    });
    expect(findMany).toHaveBeenCalledWith({
      where: { userId: 'user-1' },
      select: { word: true },
      orderBy: { word: 'asc' },
    });
  });

  it('adds a new word in NFC under a no-key-update lock on the user row', async () => {
    // Decomposed in, composed out.
    await service.addWord('user-1', 'cafe\u0301');
    const lock = (tx.$queryRaw.mock.calls[0] as [TemplateStringsArray])[0].join(
      '?',
    );
    expect(lock).toContain('FOR NO KEY UPDATE');
    expect(tx.userDictionaryWord.create).toHaveBeenCalledWith({
      data: { userId: 'user-1', word: 'caf\u00e9' },
    });
  });

  it('checks the length after normalising', async () => {
    // U+0958 is a composition exclusion: NFC turns each into two characters.
    const word = '\u0958'.repeat(64);
    expect([...word].length).toBe(64);
    await expect(service.addWord('user-1', word)).rejects.toThrow(
      BadRequestException,
    );
    // 64 characters once composed, 125 before.
    await expect(
      service.addWord('user-1', 'caf' + 'e\u0301'.repeat(61)),
    ).resolves.toBeDefined();
  });

  it('refuses words made only of dots', async () => {
    for (const word of ['.', '..', '...']) {
      await expect(service.addWord('user-1', word)).rejects.toThrow(
        BadRequestException,
      );
      await expect(service.removeWord('user-1', word)).rejects.toThrow(
        BadRequestException,
      );
    }
    expect(tx.userDictionaryWord.create).not.toHaveBeenCalled();
    expect(deleteMany).not.toHaveBeenCalled();
  });

  it('adding a word that is there changes nothing', async () => {
    tx.userDictionaryWord.findUnique.mockResolvedValue({ id: 'w1' });
    await service.addWord('user-1', 'dropbear');
    expect(tx.userDictionaryWord.count).not.toHaveBeenCalled();
    expect(tx.userDictionaryWord.create).not.toHaveBeenCalled();
  });

  it('refuses a new word when the dictionary is full', async () => {
    tx.userDictionaryWord.count.mockResolvedValue(DICTIONARY_LIMIT);
    await expect(service.addWord('user-1', 'tomatillo')).rejects.toThrow(
      BadRequestException,
    );
    expect(tx.userDictionaryWord.create).not.toHaveBeenCalled();
  });

  it('refuses control characters', async () => {
    await expect(service.addWord('user-1', 'bell\u0007')).rejects.toThrow(
      BadRequestException,
    );
    expect(tx.userDictionaryWord.create).not.toHaveBeenCalled();
  });

  it('a concurrent add of the same word is success', async () => {
    tx.userDictionaryWord.create.mockRejectedValue(
      new Prisma.PrismaClientKnownRequestError('unique', {
        code: 'P2002',
        clientVersion: 'test',
      }),
    );
    await expect(service.addWord('user-1', 'aiko')).resolves.toEqual({
      words: ['dropbear'],
      limit: DICTIONARY_LIMIT,
    });
  });

  it("removes only the user's word, in NFC", async () => {
    await service.removeWord('user-1', 'cafe\u0301');
    expect(deleteMany).toHaveBeenCalledWith({
      where: { userId: 'user-1', word: 'caf\u00e9' },
    });
  });
});
