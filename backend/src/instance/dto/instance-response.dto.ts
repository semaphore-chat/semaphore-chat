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

export class PublicSettingsResponseDto {
  @ApiProperty()
  name: string;

  @ApiProperty({ enum: RegistrationModeValues, enumName: 'RegistrationMode' })
  registrationMode: string;

  @ApiProperty({ type: 'integer', format: 'int64' })
  maxFileSizeBytes: number;

  /** Per-MIME-type attachment caps; the effective cap is the smaller of these and maxFileSizeBytes. */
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
