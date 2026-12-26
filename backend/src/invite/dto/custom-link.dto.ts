import { ApiProperty } from '@nestjs/swagger';
import { Transform } from 'class-transformer';
import { IsString, Matches, MaxLength, MinLength } from 'class-validator';
import {
  CUSTOM_LINK_MAX_LENGTH,
  CUSTOM_LINK_MIN_LENGTH,
} from '@semaphore-chat/shared';

export class SetCustomLinkDto {
  @Transform(({ value }: { value: unknown }) =>
    typeof value === 'string' ? value.trim().toLowerCase() : value,
  )
  @IsString()
  @MinLength(CUSTOM_LINK_MIN_LENGTH)
  @MaxLength(CUSTOM_LINK_MAX_LENGTH)
  @Matches(/^[a-z0-9]+(-[a-z0-9]+)*$/, {
    message:
      'name may hold letters, numbers and single hyphens between them only',
  })
  name: string;
}

export class CustomLinkDto {
  communityId: string;
  /** Null when the community has no custom link. */
  @ApiProperty({ type: 'string', nullable: true })
  name: string | null;
  /** How many people joined with it; 0 when off. */
  @ApiProperty({ type: 'integer' })
  uses: number;
  /** Whether someone without an account can register through it. */
  allowsSignUp: boolean;
}
