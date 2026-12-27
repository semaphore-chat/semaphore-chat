import {
  ArrayMaxSize,
  ArrayMinSize,
  IsArray,
  IsString,
  MaxLength,
} from 'class-validator';
import { ApiProperty } from '@nestjs/swagger';
import { E2EE_MAX_RECORDS_PER_REQUEST } from './e2ee.constants';

/** A record with the largest extension, in base64url, and room to spare. */
const MAX_RECORD_CHARS = 4096;

export class PostDmEncryptionDto {
  /** One new record, or several that the server has lost. Oldest first. */
  @ApiProperty({ type: [String] })
  @IsArray()
  @ArrayMinSize(1)
  @ArrayMaxSize(E2EE_MAX_RECORDS_PER_REQUEST)
  @IsString({ each: true })
  @MaxLength(MAX_RECORD_CHARS, { each: true })
  records: string[];
}

export class DmEncryptionDto {
  /** Every on/off record of the DM, base64url, oldest first. */
  @ApiProperty({ type: [String] })
  records: string[];

  /**
   * When this server stored each of `records`, ISO 8601, in the same order: not when it was
   * turned on or off, and not promised to rise. Records are ordered by number, never by these.
   */
  @ApiProperty({ type: [String] })
  times: string[];
}
