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
import { OIDC_PROOF_PURPOSES, OidcProofPurpose } from '../oidc-flow.store';

export const OIDC_LINKED_PURPOSES = ['link', 'confirm'] as const;

export class OidcStartLinkedRequestDto {
  @ApiProperty({ enum: OIDC_LINKED_PURPOSES })
  @IsIn(OIDC_LINKED_PURPOSES)
  purpose: (typeof OIDC_LINKED_PURPOSES)[number];

  @ApiPropertyOptional({ description: "`link`: the account's password." })
  @ValidateIf((dto: OidcStartLinkedRequestDto) => dto.purpose === 'link')
  @IsString()
  @IsNotEmpty()
  @MaxLength(128)
  password?: string;

  @ApiPropertyOptional({
    description:
      '`confirm`: PKCE S256 challenge of the app to approve, or, for a sign-in code, the random `proofNonce`.',
  })
  @ValidateIf((dto: OidcStartLinkedRequestDto) => dto.purpose === 'confirm')
  @IsString()
  @Matches(/^[A-Za-z0-9_-]{43}$/)
  codeChallenge?: string;

  @ApiPropertyOptional({
    enum: OIDC_PROOF_PURPOSES,
    enumName: 'OidcProofPurpose',
    description:
      '`confirm`: the one thing this sign-in can then prove. `approveApp` (the default) is `POST /auth/desktop/authorize`, `makeCode` is `POST /auth/device-link`, `e2eeList` is `POST /e2ee/lists` with a higher generation.',
  })
  @IsOptional()
  @IsIn(OIDC_PROOF_PURPOSES)
  confirmFor?: OidcProofPurpose;
}

export class OidcUnlinkRequestDto {
  @IsString()
  @IsNotEmpty()
  @MaxLength(128)
  password: string;
}

export class AuthMethodsProviderDto {
  buttonText: string;
  /** Whether this account is linked to the provider. */
  linked: boolean;
  /** The email or name at the provider. */
  @ApiProperty({ type: String, nullable: true })
  label: string | null;
}

export class AuthMethodsResponseDto {
  hasPassword: boolean;
  passwordSignIn: boolean;
  /** Null while provider sign-in is off. */
  @ApiProperty({ type: AuthMethodsProviderDto, nullable: true })
  provider: AuthMethodsProviderDto | null;
}
