import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import {
  IsBoolean,
  IsNotEmpty,
  IsOptional,
  IsString,
  Matches,
  MaxLength,
} from 'class-validator';

const MAX_URL = 2048;

/** Every field may be left out; what is left out stays as it is. */
export class UpdateOidcSettingsDto {
  @IsOptional()
  @IsBoolean()
  enabled?: boolean;

  /** Changing it needs `clientSecret` in the same request. */
  @IsOptional()
  @IsString()
  @MaxLength(MAX_URL)
  issuerUrl?: string;

  @IsOptional()
  @IsString()
  @MaxLength(255)
  clientId?: string;

  /** Write-only: no answer ever contains it. */
  @IsOptional()
  @IsString()
  @IsNotEmpty()
  @MaxLength(1024)
  clientSecret?: string;

  @IsOptional()
  @IsString()
  @MaxLength(512)
  @Matches(/(^|\s)openid(\s|$)/, { message: 'scopes must include openid' })
  scopes?: string;

  @IsOptional()
  @IsString()
  @IsNotEmpty()
  @MaxLength(80)
  buttonText?: string;

  @IsOptional()
  @IsBoolean()
  autoRegister?: boolean;

  @IsOptional()
  @IsBoolean()
  autoLaunch?: boolean;

  /** null or "" turns the admin claim off. */
  @IsOptional()
  @IsString()
  @MaxLength(255)
  @ApiPropertyOptional({ type: String, nullable: true })
  adminClaim?: string | null;

  /** This server's address, used when PUBLIC_APP_URL is not set. */
  @IsOptional()
  @IsString()
  @MaxLength(MAX_URL)
  @ApiPropertyOptional({ type: String, nullable: true })
  publicUrl?: string | null;

  /** Off: a password can no longer start a session. */
  @IsOptional()
  @IsBoolean()
  passwordSignIn?: boolean;

  /**
   * Needed to change the issuer, client id, secret, scope or public address
   * while password sign-in is off.
   */
  @IsOptional()
  @IsBoolean()
  confirmProviderChange?: boolean;
}

export class CheckOidcProviderDto {
  /** Left out: the saved one. */
  @IsOptional()
  @IsString()
  @MaxLength(MAX_URL)
  issuerUrl?: string;
}

export class OidcSettingsResponseDto {
  enabled: boolean;
  issuerUrl: string;
  @ApiProperty({ type: String, nullable: true })
  issuer: string | null;
  clientId: string;
  scopes: string;
  buttonText: string;
  autoRegister: boolean;
  autoLaunch: boolean;
  @ApiProperty({ type: String, nullable: true })
  adminClaim: string | null;
  @ApiProperty({ type: String, nullable: true })
  publicUrl: string | null;
  /** PUBLIC_APP_URL is set, so `publicUrl` is not used. */
  publicUrlFromEnvironment: boolean;
  /** The address to register at the provider. */
  @ApiProperty({ type: String, nullable: true })
  redirectUri: string | null;
  hasClientSecret: boolean;
  /** A secret is stored but can't be read (JWT_SECRET changed): enter it again. */
  clientSecretUnreadable: boolean;
  passwordSignIn: boolean;
  /** Whether the owner asking is linked to this provider. */
  youAreLinked: boolean;
  /** Whether that link has signed in since the provider settings changed. */
  youHaveSignedInWithIt?: boolean;
  /** OIDC_ALLOW_INSECURE_HTTP is on. */
  insecureHttpAllowed?: boolean;
  accountsWithoutPassword: number;
}

export class OidcProviderCheckResponseDto {
  ok: boolean;
  /** Why discovery failed. */
  error?: string;
  issuer?: string;
  tokenEndpointAuthMethod?: string;
  hasUserInfo?: boolean;
  /** False: app sign-in may not be able to tell that a sign-in is fresh. */
  reportsAuthTime?: boolean;
  signingAlgorithms?: string[];
}
