import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import { Transform } from 'class-transformer';
import {
  ArrayMaxSize,
  ArrayMinSize,
  IsArray,
  IsInt,
  IsNotEmpty,
  IsOptional,
  IsString,
  IsUUID,
  Matches,
  Max,
  MaxLength,
  Min,
  ValidateIf,
} from 'class-validator';
import {
  E2EE_DEVICE_STATUSES,
  E2EE_MAX_BATCH_ENTRIES,
  E2EE_MAX_ENTRY_B64_LENGTH,
  E2EE_MAX_LIST_REQUEST_BYTES,
  E2EE_MAX_USERS,
  type EeDeviceStatusValue,
} from './e2ee.constants';

const BASE64URL = /^[A-Za-z0-9_-]+$/;
const KEY_B64 = /^[A-Za-z0-9_-]{43}$/;
const SIGNATURE_B64 = /^[A-Za-z0-9_-]{86}$/;
const PROOF_NONCE_B64 = /^[A-Za-z0-9_-]{43}$/;

export class RegisterEeDeviceDto {
  @ApiProperty({
    description: "The device's Ed25519 sign key, base64url without padding.",
  })
  @IsString()
  @Matches(KEY_B64)
  signKey: string;

  @ApiProperty({
    description: "The device's X25519 seal key, base64url without padding.",
  })
  @IsString()
  @Matches(KEY_B64)
  sealKey: string;

  @ApiProperty({
    description:
      "The device's own signature for this session, base64url without padding (64 bytes, 86 characters): its sign key signs, under the label `session`, user id || session id || role (1) || suite || sign key || seal key.",
  })
  @IsString()
  @Matches(SIGNATURE_B64)
  proof: string;

  @ApiPropertyOptional({
    description:
      'Its consent for the current list, base64url without padding (64 bytes, 86 characters). Required unless the list already lists this device with these keys.',
  })
  @IsOptional()
  @IsString()
  @Matches(SIGNATURE_B64)
  consent?: string;
}

export class CreateEeListDto {
  @ApiProperty({
    description:
      'The whole list: all entries one after another, base64url without padding. One with an older generation than the newest is taken only from a session with an app device on the newest list.',
  })
  @IsString()
  @MaxLength(E2EE_MAX_LIST_REQUEST_BYTES)
  @Matches(BASE64URL)
  entries: string;

  @ApiPropertyOptional({
    description:
      "The account's password. Needed when a list already exists and this one has a higher generation. Either this or oidcFlow.",
  })
  @ValidateIf((dto: CreateEeListDto) => dto.password !== undefined)
  @IsString()
  @IsNotEmpty()
  @MaxLength(128)
  password?: string;

  @ApiPropertyOptional({
    description:
      'Instead of the password: the `flow` of a `confirm` sign-in at the provider made with `confirmFor: e2eeList` for `proofNonce`, in this session, in the last 5 minutes.',
  })
  @IsOptional()
  @IsString()
  @Matches(PROOF_NONCE_B64)
  oidcFlow?: string;

  @ApiPropertyOptional({
    description:
      'With `oidcFlow`: the 43 random base64url characters the sign-in was started with, as its `codeChallenge`.',
  })
  @ValidateIf((dto: CreateEeListDto) => !!dto.oidcFlow)
  @IsString()
  @Matches(PROOF_NONCE_B64)
  proofNonce?: string;
}

export class AddEeListEntriesDto {
  @ApiProperty({
    type: 'integer',
    minimum: 1,
    maximum: 4294967295,
    description: 'The generation of the stored list these entries continue.',
  })
  @IsInt()
  @Min(1)
  @Max(0xffffffff)
  generation: number;

  @ApiProperty({
    type: 'integer',
    minimum: 1,
    maximum: 4294967295,
    description: 'The number of the first entry in `entries` (1-based).',
  })
  @IsInt()
  @Min(1)
  @Max(0xffffffff)
  from: number;

  @ApiProperty({
    type: [String],
    maxItems: E2EE_MAX_BATCH_ENTRIES,
    description:
      'Entries to add, each base64url without padding. At most 200. They must continue the stored list.',
  })
  @IsArray()
  @ArrayMinSize(1)
  @ArrayMaxSize(E2EE_MAX_BATCH_ENTRIES)
  @IsString({ each: true })
  @MaxLength(E2EE_MAX_ENTRY_B64_LENGTH, { each: true })
  @Matches(BASE64URL, { each: true })
  entries: string[];
}

export class GetEeListsQueryDto {
  @ApiProperty({
    type: [String],
    required: false,
    description:
      'Comma-separated (or repeated) user ids whose lists to read. Only yourself and people whose DM you share are returned.',
  })
  @Transform(({ value }: { value: unknown }) => {
    if (value === undefined) return [];
    if (typeof value === 'string') {
      return value
        .split(',')
        .map((id) => id.trim())
        .filter((id) => id.length > 0);
    }
    return value;
  })
  @IsArray()
  @ArrayMaxSize(E2EE_MAX_USERS)
  @IsUUID('all', { each: true })
  userIds: string[];
}

export class EeDeviceListDto {
  @ApiProperty()
  userId: string;

  @ApiProperty({ type: 'integer', minimum: 1, maximum: 4294967295 })
  generation: number;

  @ApiProperty({ type: 'integer', minimum: 1, maximum: 4294967295 })
  number: number;

  @ApiProperty({ description: 'All entries, base64url without padding.' })
  entries: string;

  @ApiProperty({
    description: 'The 40-byte head, base64url without padding.',
  })
  head: string;

  @ApiProperty({
    description: 'The 32-byte identity, base64url without padding.',
  })
  identity: string;
}

export class EeDeviceDto {
  @ApiProperty({ description: 'The device id (UUID text).' })
  id: string;

  @ApiProperty()
  userId: string;

  @ApiProperty({ enum: [1, 2] })
  role: number;

  @ApiProperty({
    description: "The device's sign key, base64url without padding.",
  })
  signKey: string;

  @ApiProperty({
    description: "The device's seal key, base64url without padding.",
  })
  sealKey: string;

  @ApiProperty({
    type: String,
    nullable: true,
    description:
      "The device's consent to join the current list, base64url without padding.",
  })
  consent: string | null;

  @ApiProperty({
    enum: E2EE_DEVICE_STATUSES,
    enumName: 'EeDeviceStatus',
  })
  status: EeDeviceStatusValue;

  @ApiProperty({
    type: String,
    nullable: true,
    description: 'The session that registered or last used this device.',
  })
  sessionId: string | null;

  @ApiProperty({
    type: String,
    format: 'date-time',
    nullable: true,
    description: 'When this device was last seen.',
  })
  lastUsedAt: string | null;
}

export class EeMeResponseDto {
  @ApiProperty({ type: [EeDeviceListDto] })
  lists: EeDeviceListDto[];

  @ApiProperty({ type: [EeDeviceDto] })
  devices: EeDeviceDto[];

  @ApiProperty({
    type: 'integer',
    description: 'The server time in seconds since 1970.',
  })
  now: number;

  @ApiProperty({
    description:
      'Whether a key is sealed to a device on your newest list, that is whether starting over would lose messages.',
  })
  sealed: boolean;
}

export class EeListHeadDto {
  @ApiProperty()
  userId: string;

  @ApiProperty({ type: 'integer', minimum: 1, maximum: 4294967295 })
  generation: number;

  @ApiProperty({ type: 'integer', minimum: 1, maximum: 4294967295 })
  number: number;

  @ApiProperty({
    description: 'The 40-byte head, base64url without padding.',
  })
  head: string;

  @ApiPropertyOptional({
    type: [String],
    description:
      'Only in the answer to the list’s owner: ids of app devices these entries removed for which no session was known, so none was ended.',
  })
  sessionUnknown?: string[];
}
