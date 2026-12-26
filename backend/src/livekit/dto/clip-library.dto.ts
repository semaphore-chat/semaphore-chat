import {
  IsBoolean,
  IsEnum,
  IsUUID,
  IsOptional,
  ValidateIf,
} from 'class-validator';
import { ApiProperty } from '@nestjs/swagger';
import { ClipNameField } from '../clip-name';

/**
 * DTO for updating a replay clip (e.g., toggling public visibility)
 */
export class UpdateClipDto {
  /**
   * Whether the clip should be publicly visible on user's profile
   */
  @IsOptional()
  @IsBoolean()
  isPublic?: boolean;

  /**
   * A new name. It also names the downloaded file. A clip that is already
   * posted keeps the file name it was posted with.
   */
  @ClipNameField()
  name?: string;
}

/**
 * DTO for sharing an existing clip to a channel or DM
 */
export class ShareClipDto {
  /**
   * Where to share the clip
   * - 'channel': Post to specified channel
   * - 'dm': Send to specified DM group
   */
  @ApiProperty({
    enum: ['channel', 'dm'],
    enumName: 'ShareClipDestination',
  })
  @IsEnum(['channel', 'dm'], {
    message: 'Destination must be channel or dm',
  })
  destination: 'channel' | 'dm';

  /**
   * Required if destination is 'channel'
   * Channel ID to post the clip to
   */
  @ValidateIf((o: ShareClipDto) => o.destination === 'channel')
  @IsUUID()
  targetChannelId?: string;

  /**
   * Required if destination is 'dm'
   * Direct message group ID to send clip to
   */
  @ValidateIf((o: ShareClipDto) => o.destination === 'dm')
  @IsUUID()
  targetDirectMessageGroupId?: string;
}

/**
 * Response DTO for a single clip in the library
 */
export class ClipResponseDto {
  id: string;
  fileId: string;
  channelId: string | null;
  @ApiProperty({ type: 'integer' })
  durationSeconds: number;
  isPublic: boolean;
  capturedAt: Date;
  downloadUrl: string;
  @ApiProperty({ type: 'integer', format: 'int64' })
  sizeBytes: number;
  filename: string;

  /**
   * The name its owner gave it; null for a clip that was never named
   */
  @ApiProperty({ type: String, nullable: true })
  name: string | null;

  /**
   * Whether /file/{fileId}/thumbnail has a picture of the clip
   */
  hasThumbnail: boolean;

  /**
   * Anyone's voice is in it, its owner's own microphone included, as the app
   * that made it said. False for
   * a clip the server captured.
   */
  hasVoices: boolean;
}

/**
 * Response DTO for sharing a clip
 */
export class ShareClipResponseDto {
  messageId: string;
  clipId: string;
  @ApiProperty({
    enum: ['channel', 'dm'],
    enumName: 'ShareClipDestination',
  })
  destination: 'channel' | 'dm';
}
