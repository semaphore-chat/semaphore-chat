import { ApiProperty } from '@nestjs/swagger';

/** The signed-in user's own spelling dictionary. */
export class DictionaryResponseDto {
  /** Every word, sorted. */
  words: string[];
  /** The most words the dictionary holds. */
  @ApiProperty({ type: 'integer' })
  limit: number;
}
