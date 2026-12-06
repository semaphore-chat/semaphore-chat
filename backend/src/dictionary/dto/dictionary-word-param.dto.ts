import { IsString, Length, Matches } from 'class-validator';

/**
 * A word in the path, no whitespace. The length here only bounds the raw value: the service
 * normalises the word to NFC first and then checks it (at most 64 characters, no control
 * characters, not only dots).
 */
export class DictionaryWordParamDto {
  @IsString()
  @Length(1, 256)
  @Matches(/^\S+$/, { message: 'word must have no whitespace' })
  word: string;
}
