import { BadRequestException, Injectable } from '@nestjs/common';
import { Prisma } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { DictionaryResponseDto } from './dto/dictionary-response.dto';

/** The most words one user's dictionary holds. */
export const DICTIONARY_LIMIT = 5000;

/**
 * A user's own spelling dictionary. Every method takes the signed-in user's id and touches only
 * that user's rows: the dictionary is never shared with anyone.
 */
@Injectable()
export class DictionaryService {
  constructor(private readonly databaseService: DatabaseService) {}

  async getWords(userId: string): Promise<DictionaryResponseDto> {
    const rows = await this.databaseService.userDictionaryWord.findMany({
      where: { userId },
      select: { word: true },
      orderBy: { word: 'asc' },
    });
    return { words: rows.map((row) => row.word), limit: DICTIONARY_LIMIT };
  }

  /**
   * Adds a word. Adding one that is already there changes nothing, so a client can retry. A full
   * dictionary refuses a new word; the user row is locked while counting, so two devices adding
   * at once can't go past the limit.
   */
  async addWord(userId: string, word: string): Promise<DictionaryResponseDto> {
    // eslint-disable-next-line no-control-regex
    if (/[\u0000-\u001f\u007f-\u009f]/.test(word)) {
      throw new BadRequestException('word must have no control characters');
    }
    const normalized = word.normalize('NFC');
    try {
      await this.databaseService.$transaction(async (tx) => {
        await tx.$queryRaw`SELECT 1 FROM "User" WHERE "id" = ${userId} FOR UPDATE`;
        const existing = await tx.userDictionaryWord.findUnique({
          where: { userId_word: { userId, word: normalized } },
          select: { id: true },
        });
        if (existing) return;
        const count = await tx.userDictionaryWord.count({ where: { userId } });
        if (count >= DICTIONARY_LIMIT) {
          throw new BadRequestException(
            `Your dictionary is full (${DICTIONARY_LIMIT} words)`,
          );
        }
        await tx.userDictionaryWord.create({
          data: { userId, word: normalized },
        });
      });
    } catch (error) {
      // Another request added the same word first: that's the result this one wanted.
      if (!(
        error instanceof Prisma.PrismaClientKnownRequestError &&
        error.code === 'P2002'
      )) {
        throw error;
      }
    }
    return this.getWords(userId);
  }

  /** Removes a word. Removing one that isn't there changes nothing. */
  async removeWord(
    userId: string,
    word: string,
  ): Promise<DictionaryResponseDto> {
    await this.databaseService.userDictionaryWord.deleteMany({
      where: { userId, word: word.normalize('NFC') },
    });
    return this.getWords(userId);
  }
}
