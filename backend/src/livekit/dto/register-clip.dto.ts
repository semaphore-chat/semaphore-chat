import { IsBoolean, IsEnum, IsUUID, ValidateIf } from 'class-validator';
import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import { ClipNameField } from '../clip-name';
import { ClipResponseDto } from './clip-library.dto';

const DESTINATIONS = ['library', 'channel', 'dm'] as const;

/** Make a clip of an MP4 the caller uploaded as `REPLAY_CLIP`. */
export class RegisterClipDto {
  @IsUUID()
  fileId: string;

  /**
   * The voice channel whose call it is from; absent for a DM call. The caller
   * needs the right to capture replays there.
   */
  @ValidateIf((_, value) => value !== undefined && value !== null)
  @IsUUID()
  @ApiPropertyOptional({ type: String, format: 'uuid' })
  channelId?: string;

  /** A name for the clip; it also names the downloaded file. */
  @ClipNameField({ blankIsAbsent: true })
  name?: string;

  /** Anyone's voice is in the file, the uploader's own microphone included. */
  @IsBoolean()
  hasVoices: boolean;

  /** Where to post it besides the library (default: the library only). */
  @ValidateIf((_, value) => value !== undefined)
  @IsEnum(DESTINATIONS, {
    message: 'Destination must be library, channel or dm',
  })
  @ApiPropertyOptional({
    enum: DESTINATIONS,
    enumName: 'RegisterClipDestination',
  })
  destination?: (typeof DESTINATIONS)[number];

  /** Required if destination is 'channel'. */
  @ValidateIf((o: RegisterClipDto) => o.destination === 'channel')
  @IsUUID()
  targetChannelId?: string;

  /** Required if destination is 'dm'. */
  @ValidateIf((o: RegisterClipDto) => o.destination === 'dm')
  @IsUUID()
  targetDirectMessageGroupId?: string;
}

/** The registered clip, and what became of its message. */
export class RegisterClipResponseDto extends ClipResponseDto {
  /** The posted message, when a destination was given and it went through. */
  @ApiProperty({ type: String, required: false })
  messageId?: string;

  /** Why it wasn't posted. The clip is in the library all the same. */
  @ApiProperty({ type: String, required: false })
  notPosted?: string;
}
