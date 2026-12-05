import { IsString, Length, Matches } from 'class-validator';

/** A word in the path: one to 64 characters, no whitespace. The service also refuses control characters. */
export class DictionaryWordParamDto {
  @IsString()
  @Length(1, 64)
  @Matches(/^\S+$/, { message: 'word must have no whitespace' })
  word: string;
}
