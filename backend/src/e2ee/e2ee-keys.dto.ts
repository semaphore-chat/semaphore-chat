import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import { Transform, Type } from 'class-transformer';
import {
  ArrayMaxSize,
  ArrayMinSize,
  IsArray,
  IsInt,
  IsOptional,
  IsString,
  IsUUID,
  Matches,
  Max,
  MaxLength,
  Min,
  ValidateNested,
} from 'class-validator';
import {
  E2EE_KEY_REF_B64_LENGTH,
  E2EE_MAX_HEADER_B64_LENGTH,
  E2EE_MAX_KEY_REFS,
  E2EE_MAX_KEY_SEALS,
  E2EE_MAX_MISSING_KEYS,
  E2EE_MAX_NOTE_B64_LENGTH,
  E2EE_MAX_SEALS_PER_KEY,
  E2EE_SEALED_KEY_B64_LENGTH,
} from './e2ee.constants';

const BASE64URL = /^[A-Za-z0-9_-]+$/;
const DEVICE_ID =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const KEY_REF_B64 = new RegExp(`^[A-Za-z0-9_-]{${E2EE_KEY_REF_B64_LENGTH}}$`);
const SEALED_KEY_B64 = new RegExp(
  `^[A-Za-z0-9_-]{${E2EE_SEALED_KEY_B64_LENGTH}}$`,
);

function splitList(value: unknown): unknown {
  if (value === undefined) return [];
  if (typeof value === 'string') {
    return value
      .split(',')
      .map((item) => item.trim())
      .filter((item) => item.length > 0);
  }
  return value;
}

export class EeKeySealDto {
  @ApiProperty({
    description: 'The user whose active device this seal is for.',
  })
  @IsUUID()
  user: string;

  @ApiProperty({ description: 'The device id this seal is for.' })
  @IsString()
  @Matches(DEVICE_ID)
  device: string;

  @ApiProperty({
    description:
      'The sealed sending key, base64url without padding (81 bytes, 108 characters).',
  })
  @IsString()
  @Matches(SEALED_KEY_B64)
  sealed: string;
}

export class PostEeKeyDto {
  @ApiProperty({ description: 'The direct message group id.' })
  @IsUUID()
  dm: string;

  @ApiProperty({ description: 'The calling device id.' })
  @IsString()
  @Matches(DEVICE_ID)
  device: string;

  @ApiProperty({
    description: 'The sending key header, base64url without padding.',
  })
  @IsString()
  @MaxLength(E2EE_MAX_HEADER_B64_LENGTH)
  @Matches(BASE64URL)
  header: string;

  @ApiProperty({
    type: [EeKeySealDto],
    maxItems: E2EE_MAX_SEALS_PER_KEY,
    description:
      'One seal for every active entry of both device lists, base64url without padding.',
  })
  @IsArray()
  @ArrayMaxSize(E2EE_MAX_SEALS_PER_KEY)
  @ValidateNested({ each: true })
  @Type(() => EeKeySealDto)
  seals: EeKeySealDto[];
}

export class GetEeKeysQueryDto {
  @ApiProperty({
    type: [String],
    description:
      'Comma-separated (or repeated) key refs, base64url without padding. One to 100.',
  })
  @Transform(({ value }: { value: unknown }) => splitList(value))
  @IsArray()
  @ArrayMinSize(1)
  @ArrayMaxSize(E2EE_MAX_KEY_REFS)
  @IsString({ each: true })
  @Matches(KEY_REF_B64, { each: true })
  refs: string[];
}

export class GetEeMissingKeysQueryDto {
  @ApiProperty({ description: 'The device id that has no seal yet.' })
  @IsString()
  @Matches(DEVICE_ID)
  device: string;

  @ApiPropertyOptional({
    description:
      'The last ref of the previous page, to continue after it. Base64url without padding.',
  })
  @IsOptional()
  @IsString()
  @Matches(KEY_REF_B64)
  before?: string;

  @ApiPropertyOptional({
    type: 'integer',
    minimum: 1,
    maximum: E2EE_MAX_MISSING_KEYS,
    description: 'How many refs at most. Defaults to 300.',
  })
  @IsOptional()
  @Type(() => Number)
  @IsInt()
  @Min(1)
  @Max(E2EE_MAX_MISSING_KEYS)
  limit?: number;
}

export class EeKeyRefSealDto {
  @ApiProperty({
    description: 'The key ref, base64url without padding.',
  })
  @IsString()
  @Matches(KEY_REF_B64)
  keyRef: string;

  @ApiProperty({
    description:
      'The sealed sending key, base64url without padding (81 bytes, 108 characters).',
  })
  @IsString()
  @Matches(SEALED_KEY_B64)
  sealed: string;
}

export class PostEeKeySealsDto {
  @ApiProperty({ description: 'The own device the seals are for.' })
  @IsString()
  @Matches(DEVICE_ID)
  device: string;

  @ApiProperty({
    type: [EeKeyRefSealDto],
    minItems: 1,
    maxItems: E2EE_MAX_KEY_SEALS,
    description: 'One to 300 seals for the target device.',
  })
  @IsArray()
  @ArrayMinSize(1)
  @ArrayMaxSize(E2EE_MAX_KEY_SEALS)
  @ValidateNested({ each: true })
  @Type(() => EeKeyRefSealDto)
  seals: EeKeyRefSealDto[];
}

export class DeleteEeSealQueryDto {
  @ApiPropertyOptional({
    description:
      'The device whose seal is deleted. Must be the current session device.',
  })
  @IsOptional()
  @IsString()
  @Matches(DEVICE_ID)
  device?: string;
}

export class PutEeHandoverDto {
  @ApiProperty({
    description: 'The handover note, base64url without padding.',
  })
  @IsString()
  @MaxLength(E2EE_MAX_NOTE_B64_LENGTH)
  @Matches(BASE64URL)
  note: string;
}

export class EeSealedKeyDto {
  @ApiProperty()
  device: string;

  @ApiProperty({
    description: 'The sealed sending key, base64url without padding.',
  })
  sealed: string;
}

export class EeKeyDto {
  @ApiProperty({ description: 'The key ref, base64url without padding.' })
  ref: string;

  @ApiProperty({ description: 'The header, base64url without padding.' })
  header: string;

  @ApiProperty({
    type: [EeSealedKeyDto],
    description: 'The seals for the caller’s own devices.',
  })
  seals: EeSealedKeyDto[];
}

export class EeKeyHeaderDto {
  @ApiProperty({ description: 'The key ref, base64url without padding.' })
  ref: string;

  @ApiProperty({ description: 'The header, base64url without padding.' })
  header: string;
}

export class EeKeyStoredDto {
  @ApiProperty({ description: 'The key ref, base64url without padding.' })
  ref: string;

  @ApiProperty({ description: 'The header, base64url without padding.' })
  header: string;
}

export const EE_KEY_SEAL_STATUSES = ['stored', 'present', 'unknown'] as const;
export type EeKeySealStatus = (typeof EE_KEY_SEAL_STATUSES)[number];

export class EeKeySealResultDto {
  @ApiProperty({ description: 'The key ref, base64url without padding.' })
  ref: string;

  @ApiProperty({
    enum: EE_KEY_SEAL_STATUSES,
    enumName: 'EeKeySealStatus',
    description:
      'Whether the seal was stored now, was already there, or the key is unknown.',
  })
  status: EeKeySealStatus;
}

export class EeHandoverDto {
  @ApiProperty()
  deviceId: string;

  @ApiProperty({ description: 'The handover note, base64url without padding.' })
  note: string;

  @ApiProperty({ type: String, format: 'date-time' })
  createdAt: string;
}
