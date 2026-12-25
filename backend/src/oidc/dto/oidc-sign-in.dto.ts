import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import {
  IsNotEmpty,
  IsOptional,
  IsString,
  Matches,
  MaxLength,
  MinLength,
} from 'class-validator';
import {
  PASSWORD_MAX_LENGTH,
  PASSWORD_MAX_LENGTH_MESSAGE,
  USERNAME_MAX_LENGTH,
  USERNAME_MAX_LENGTH_MESSAGE,
  USERNAME_MIN_LENGTH,
  USERNAME_MIN_LENGTH_MESSAGE,
  USERNAME_PATTERN_MESSAGE,
} from '@/common/constants/credential-rules.constant';

const FLOW_ID = /^[A-Za-z0-9_-]{43}$/;

export class OidcStartRequestDto {
  @ApiPropertyOptional({
    description:
      'PKCE S256 challenge of a desktop or Android app waiting to be approved. The person then signs in at the provider again.',
  })
  @IsOptional()
  @IsString()
  @Matches(/^[A-Za-z0-9_-]{43}$/)
  codeChallenge?: string;
}

export class OidcStartResponseDto {
  /** The provider's page to send the browser to. */
  url: string;
  /** The attempt; it is bound to this browser by a cookie. */
  flow: string;
}

export class OidcFlowRequestDto {
  @IsString()
  @Matches(FLOW_ID)
  flow: string;
}

export class OidcCreateAccountRequestDto extends OidcFlowRequestDto {
  @IsString()
  @MinLength(USERNAME_MIN_LENGTH, { message: USERNAME_MIN_LENGTH_MESSAGE })
  @MaxLength(USERNAME_MAX_LENGTH, { message: USERNAME_MAX_LENGTH_MESSAGE })
  @Matches(/^[a-zA-Z0-9_-]+$/, { message: USERNAME_PATTERN_MESSAGE })
  username: string;

  @ApiPropertyOptional({
    description: 'An instance invite: the account joins its communities.',
  })
  @IsOptional()
  @IsString()
  @MaxLength(255)
  inviteCode?: string;
}

export class OidcLinkExistingRequestDto extends OidcFlowRequestDto {
  @IsString()
  @IsNotEmpty()
  @MaxLength(128)
  username: string;

  @IsString()
  @IsNotEmpty()
  @MaxLength(PASSWORD_MAX_LENGTH, { message: PASSWORD_MAX_LENGTH_MESSAGE })
  password: string;
}

export const OIDC_RESOLVE_STATUSES = [
  'signedIn',
  'newAccount',
  'confirmLink',
  'confirmed',
] as const;

export class OidcResolveResponseDto {
  @ApiProperty({ enum: OIDC_RESOLVE_STATUSES })
  status: (typeof OIDC_RESOLVE_STATUSES)[number];

  /** `signedIn`: as in the answer of POST /auth/login. */
  accessToken?: string;
  refreshToken?: string;

  /** `newAccount`: false when only an existing account can be linked. */
  canCreate?: boolean;
  /** `newAccount`: may be empty. */
  suggestedUsername?: string;
  /** `newAccount`, `confirmLink`: the email or name at the provider. */
  label?: string;
  /** `newAccount`: an account here has the provider's email. */
  emailInUse?: boolean;
}
