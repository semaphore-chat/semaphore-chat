import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import {
  IsIn,
  IsNotEmpty,
  IsOptional,
  IsString,
  Matches,
  MaxLength,
  ValidateIf,
} from 'class-validator';
import { CLIENT_TYPES, ClientType } from '../client-type.util';
import {
  CODE_CHALLENGE_PATTERN,
  CODE_VERIFIER_PATTERN,
  GRANT_ID_PATTERN,
} from '../device-login-grant.service';

export class StartDeviceLinkRequestDto {
  @ApiPropertyOptional({
    description: "The account's password. Either this or `oidcFlow`.",
  })
  @ValidateIf((dto: StartDeviceLinkRequestDto) => !dto.oidcFlow)
  @IsString()
  @IsNotEmpty()
  @MaxLength(128)
  password?: string;

  @ApiPropertyOptional({
    description:
      'Instead of the password: the `flow` of a `confirm` sign-in at the provider made with `confirmFor: makeCode` for `proofNonce`, in this session, in the last 5 minutes.',
  })
  @IsOptional()
  @IsString()
  @Matches(/^[A-Za-z0-9_-]{43}$/)
  oidcFlow?: string;

  @ApiPropertyOptional({
    description:
      'With `oidcFlow`: the 43 random base64url characters the sign-in was started with, as its `codeChallenge`.',
  })
  @ValidateIf((dto: StartDeviceLinkRequestDto) => !!dto.oidcFlow)
  @IsString()
  @Matches(CODE_CHALLENGE_PATTERN)
  proofNonce?: string;
}

export class StartDeviceLinkResponseDto {
  id: string;
  /** For the QR code. */
  secret: string;
  /** Eight letters to type instead; show them as XXXX-XXXX. */
  userCode: string;
  /** The server's public address, or null when it knows none. */
  @ApiProperty({ type: String, nullable: true })
  serverUrl: string | null;
  @ApiProperty({ type: 'integer' })
  expiresInSeconds: number;
}

export class LinkedDeviceDto {
  /** What the new device calls itself: not proof of anything. */
  name: string;

  @ApiProperty({ enum: CLIENT_TYPES, enumName: 'ClientType' })
  clientType: ClientType;
}

export const DEVICE_LINK_STATUSES = [
  'waiting',
  'scanned',
  'approved',
  'done',
] as const;

export class DeviceLinkResponseDto {
  @ApiProperty({ enum: DEVICE_LINK_STATUSES, enumName: 'DeviceLinkStatus' })
  status: (typeof DEVICE_LINK_STATUSES)[number];

  @ApiProperty({ type: LinkedDeviceDto, nullable: true })
  device: LinkedDeviceDto | null;

  /** Six digits the new device shows too. */
  @ApiProperty({ type: String, nullable: true })
  digits: string | null;

  @ApiProperty({ type: 'integer' })
  expiresInSeconds: number;
}

export class ClaimDeviceLinkRequestDto {
  @ApiPropertyOptional({
    description: 'From the QR code. Either this or `userCode`.',
  })
  @IsOptional()
  @IsString()
  @Matches(/^[A-Za-z0-9_-]{43}$/)
  secret?: string;

  @ApiPropertyOptional({
    description:
      'The typed letters; case, spaces and dashes do not matter. Either this or `secret`.',
  })
  @IsOptional()
  @IsString()
  @MaxLength(32)
  userCode?: string;

  @ApiProperty({
    description:
      "PKCE S256 code challenge: base64url SHA-256 of the new device's code verifier",
  })
  @IsString()
  @Matches(CODE_CHALLENGE_PATTERN)
  codeChallenge: string;

  @ApiPropertyOptional({ enum: ['S256'], enumName: 'CodeChallengeMethod' })
  @IsOptional()
  @IsIn(['S256'])
  codeChallengeMethod?: 'S256';
}

export class ClaimDeviceLinkResponseDto {
  /** For poll, then POST /auth/desktop/token. */
  code: string;
  /** Six digits the signed-in device shows too. */
  digits: string;
  @ApiProperty({ type: 'integer' })
  expiresInSeconds: number;
}

export class PollDeviceLinkRequestDto {
  @IsString()
  @Matches(GRANT_ID_PATTERN)
  code: string;

  @IsString()
  @Matches(CODE_VERIFIER_PATTERN)
  codeVerifier: string;
}

export const DEVICE_LINK_POLL_STATUSES = [
  'waiting',
  'approved',
  'refused',
  'expired',
] as const;

export class PollDeviceLinkResponseDto {
  @ApiProperty({
    enum: DEVICE_LINK_POLL_STATUSES,
    enumName: 'DeviceLinkPollStatus',
  })
  status: (typeof DEVICE_LINK_POLL_STATUSES)[number];
}
