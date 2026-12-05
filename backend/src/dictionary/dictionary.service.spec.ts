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

  it('adds a new word in NFC under the user row lock', async () => {
    await service.addWord('user-1', 'café');
    expect(tx.$queryRaw).toHaveBeenCalled();
    expect(tx.userDictionaryWord.create).toHaveBeenCalledWith({
      data: { userId: 'user-1', word: 'café' },
    });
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

  it("removes only the user's word", async () => {
    await service.removeWord('user-1', 'dropbear');
    expect(deleteMany).toHaveBeenCalledWith({
      where: { userId: 'user-1', word: 'dropbear' },
    });
  });
});
