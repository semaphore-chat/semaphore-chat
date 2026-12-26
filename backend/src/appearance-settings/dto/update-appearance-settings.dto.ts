import {
  ValidateIf,
  IsIn,
  IsBoolean,
  Matches,
  IsString,
} from 'class-validator';
import { Transform } from 'class-transformer';
import { ApiPropertyOptional } from '@nestjs/swagger';
import {
  CustomLookDto,
  IsCustomLook,
  LowercaseLookColors,
} from './custom-look.dto';

/** A theme id. Unknown ones are accepted: an app can be newer than the server. */
const THEME_ID = /^[a-z][a-z0-9-]{0,31}$/;

export class UpdateAppearanceSettingsDto {
  @ValidateIf((_, value) => value !== undefined)
  @IsIn(['dark', 'light'])
  @ApiPropertyOptional({ enum: ['dark', 'light'], enumName: 'ThemeMode' })
  themeMode?: string;

  @ValidateIf((_, value) => value !== undefined)
  @IsIn([
    'teal',
    'blue',
    'indigo',
    'purple',
    'rose',
    'red',
    'orange',
    'amber',
    'lime',
    'emerald',
    'cyan',
    'slate',
  ])
  @ApiPropertyOptional({
    enum: [
      'teal',
      'blue',
      'indigo',
      'purple',
      'rose',
      'red',
      'orange',
      'amber',
      'lime',
      'emerald',
      'cyan',
      'slate',
    ],
    enumName: 'AccentColor',
  })
  accentColor?: string;

  @ValidateIf((_, value) => value !== undefined)
  @IsIn(['minimal', 'balanced', 'vibrant'])
  @ApiPropertyOptional({
    enum: ['minimal', 'balanced', 'vibrant'],
    enumName: 'ThemeIntensity',
  })
  intensity?: string;

  @ValidateIf((_, value) => value !== undefined)
  @IsString()
  @Matches(/^#[0-9a-fA-F]{6}$/, {
    message: 'baseColor must be a #rrggbb color',
  })
  @Transform(({ value }: { value: unknown }) =>
    typeof value === 'string' ? value.toLowerCase() : value,
  )
  @ApiPropertyOptional({
    type: String,
    pattern: '^#[0-9a-fA-F]{6}$',
    example: '#8e75ff',
    description:
      'Base colour as six hex digits, either case; stored as lowercase #rrggbb',
  })
  baseColor?: string;

  @ValidateIf((_, value) => value !== undefined)
  @IsBoolean()
  @ApiPropertyOptional({
    type: Boolean,
    description: 'Follow the operating system light/dark setting',
  })
  matchSystem?: boolean;

  @ValidateIf((_, value) => value !== undefined)
  @IsBoolean()
  @ApiPropertyOptional({
    type: Boolean,
    description:
      'Load pictures, site icons, GIFs and webhook avatars from other sites automatically (false: text only)',
  })
  loadRemoteContent?: boolean;

  @ValidateIf((_, value) => value !== undefined)
  @IsBoolean()
  @ApiPropertyOptional({
    type: Boolean,
    description:
      "Keep my voice out of other people's replays (our apps obey it; the server can't enforce it)",
  })
  keepVoiceOutOfReplays?: boolean;

  @ValidateIf((_, value) => value !== undefined && value !== null)
  @IsString()
  @Matches(THEME_ID, { message: 'darkTheme must be a theme id' })
  @ApiPropertyOptional({
    type: String,
    nullable: true,
    pattern: THEME_ID.source,
    description: 'Named theme for dark mode; null = the custom look',
  })
  darkTheme?: string | null;

  @ValidateIf((_, value) => value !== undefined && value !== null)
  @IsString()
  @Matches(THEME_ID, { message: 'lightTheme must be a theme id' })
  @ApiPropertyOptional({
    type: String,
    nullable: true,
    pattern: THEME_ID.source,
    description: 'Named theme for light mode; null = the custom look',
  })
  lightTheme?: string | null;

  @ValidateIf((_, value) => value !== undefined)
  @IsString()
  @Matches(/^#[0-9a-fA-F]{6}$/, {
    message: 'customBaseColor must be a #rrggbb color',
  })
  @Transform(({ value }: { value: unknown }) =>
    typeof value === 'string' ? value.toLowerCase() : value,
  )
  @ApiPropertyOptional({
    type: String,
    pattern: '^#[0-9a-fA-F]{6}$',
    description: "The person's own color, whatever theme is shown",
  })
  customBaseColor?: string;

  @ValidateIf((_, value) => value !== undefined)
  @IsIn(['minimal', 'balanced', 'vibrant'])
  @ApiPropertyOptional({
    enum: ['minimal', 'balanced', 'vibrant'],
    enumName: 'ThemeIntensity',
  })
  customIntensity?: string;

  @ValidateIf((_, value) => value !== undefined && value !== null)
  @IsCustomLook('dark')
  @LowercaseLookColors()
  @ApiPropertyOptional({ type: () => CustomLookDto, nullable: true })
  customDark?: CustomLookDto | null;

  @ValidateIf((_, value) => value !== undefined && value !== null)
  @IsCustomLook('light')
  @LowercaseLookColors()
  @ApiPropertyOptional({ type: () => CustomLookDto, nullable: true })
  customLight?: CustomLookDto | null;
}
