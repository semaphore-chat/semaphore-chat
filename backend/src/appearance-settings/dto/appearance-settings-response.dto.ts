import { ApiProperty, ApiPropertyOptional } from '@nestjs/swagger';
import { CustomLookDto } from './custom-look.dto';

export class AppearanceSettingsResponseDto {
  id: string;
  userId: string;
  themeMode: string;
  /** What an app without themes draws, as are `intensity` and `baseColor`. */
  accentColor: string;
  intensity: string;
  baseColor: string;
  /** Named theme for dark mode; null = the custom look. */
  @ApiProperty({ type: String, nullable: true })
  darkTheme: string | null;
  @ApiProperty({ type: String, nullable: true })
  lightTheme: string | null;
  /** The person's own color, whatever theme is shown. */
  customBaseColor: string;
  customIntensity: string;
  /** The custom look of dark mode; null = `customBaseColor` and `customIntensity`. */
  @ApiProperty({ type: () => CustomLookDto, nullable: true })
  customDark: CustomLookDto | null;
  @ApiProperty({ type: () => CustomLookDto, nullable: true })
  customLight: CustomLookDto | null;
  matchSystem: boolean;
  /** Load pictures, site icons, GIFs and webhook avatars from other sites automatically. */
  loadRemoteContent: boolean;
  /** Keep my voice out of other people's replays. Absent from older servers. */
  @ApiPropertyOptional({ type: Boolean })
  keepVoiceOutOfReplays?: boolean;
  createdAt: Date;
  updatedAt: Date;
}
