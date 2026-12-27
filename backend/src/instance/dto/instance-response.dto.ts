import { ApiProperty } from '@nestjs/swagger';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import { RegistrationModeValues } from '@/common/enums/swagger-enums';

export class AttachmentTypeCapsDto {
  @ApiProperty({ type: 'integer', format: 'int64' })
  imageBytes: number;

  @ApiProperty({ type: 'integer', format: 'int64' })
  videoBytes: number;

  @ApiProperty({ type: 'integer', format: 'int64' })
  audioBytes: number;

  @ApiProperty({ type: 'integer', format: 'int64' })
  documentBytes: number;
}

export class PublicOidcDto {
  /** The text for the sign-in button. */
  buttonText: string;
  /** Start the provider sign-in without waiting for a click. */
  autoLaunch: boolean;
  /**
   * The sign-in page on the server's own address. A page open on another
   * address goes there first: the sign-in cookie would not come back.
   */
  startUrl: string;
}

export class PublicSettingsResponseDto {
  @ApiProperty()
  name: string;

  /**
   * Raised when the server gains something apps must detect; not the version.
   */
  @ApiProperty({ type: 'integer' })
  apiLevel: number;

  @ApiProperty({ enum: RegistrationModeValues, enumName: 'RegistrationMode' })
  registrationMode: string;

  @ApiProperty({ type: 'integer', format: 'int64' })
  maxFileSizeBytes: number;

  /**
   * Per-MIME-type attachment caps, each equal to maxFileSizeBytes: there is
   * one limit. Kept for apps that read them.
   */
  @ApiProperty({ type: AttachmentTypeCapsDto })
  attachmentTypeCaps: AttachmentTypeCapsDto;

  /** The longest message text a client may send, in Unicode code points. */
  @ApiProperty({ type: 'integer', example: MAX_MESSAGE_LENGTH })
  maxMessageLength: number;

  /** Whether the Giphy GIF picker is available (GIPHY_API_KEY configured). */
  @ApiProperty()
  gifSearchEnabled: boolean;

  @ApiProperty()
  passwordResetEnabled: boolean;

  /**
   * The desktop app can sign in through the browser (POST
   * /auth/desktop/authorize and /auth/desktop/token). Older servers don't
   * send it: the app hides the button for them.
   */
  @ApiProperty()
  desktopBrowserLogin: boolean;

  /**
   * The Android app can sign in through the browser: the web page's
   * `/#/desktop-login?return=android` hands the code back to the app with an
   * intent for its package instead of a loopback redirect. Older servers
   * don't send it: the app hides the button for them.
   */
  @ApiProperty()
  appBrowserLogin: boolean;

  /**
   * A signed-in device can show a code that signs another one in
   * (/auth/device-link). False when an admin switched it off; older servers
   * don't send it: apps treat that as false.
   */
  @ApiProperty()
  deviceLinkSignIn: boolean;

  /**
   * Signing in with a code passes on the two optional opaque texts:
   * `deviceNote` (claim to status) and `approvalNote` (approve to poll).
   * Older servers don't send it and drop both.
   */
  @ApiProperty()
  deviceLinkNotes: boolean;

  /**
   * Encrypted direct messages are available (/e2ee). False by default; older
   * servers don't send it: apps treat that as false.
   */
  @ApiProperty()
  encryptedDms: boolean;

  /** Off: a password can't start a session and nobody can register with one. */
  @ApiProperty()
  passwordSignIn: boolean;

  /** Signing in with the server's own OpenID Connect provider; null = off. */
  @ApiProperty({ type: PublicOidcDto, nullable: true })
  oidc: PublicOidcDto | null;
}

export class InstanceStatsResponseDto {
  @ApiProperty({ type: 'integer' })
  totalUsers: number;
  @ApiProperty({ type: 'integer' })
  totalCommunities: number;
  @ApiProperty({ type: 'integer' })
  totalChannels: number;
  @ApiProperty({ type: 'integer' })
  totalMessages: number;
  @ApiProperty({ type: 'integer' })
  activeInvites: number;
  @ApiProperty({ type: 'integer' })
  bannedUsers: number;
}
