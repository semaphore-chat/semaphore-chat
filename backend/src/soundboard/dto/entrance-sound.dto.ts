import { ApiProperty } from '@nestjs/swagger';
import { IsUUID, ValidateIf } from 'class-validator';

/** A member's entrance sound in one community. */
export class EntranceSoundDto {
  communityId: string;
  @ApiProperty({ type: String, nullable: true })
  soundId: string | null;
  /** The row is still here, but the sound it picked was deleted. */
  soundDeleted: boolean;
}

export class SetEntranceSoundDto {
  /** The sound to play on joining, or null for none. */
  @ApiProperty({ type: String, nullable: true })
  @ValidateIf((_dto: SetEntranceSoundDto, value: unknown) => value !== null)
  @IsUUID('all')
  soundId: string | null;
}
