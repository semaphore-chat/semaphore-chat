import { IsNotEmpty, IsString, MaxLength } from 'class-validator';
import { ApiProperty } from '@nestjs/swagger';
import { MAX_SEALED_REACTION_CHARS } from '../sealed.constants';

/** A person's whole encrypted reaction set for one message, base64url. */
export class SealedReactionRequestDto {
  @ApiProperty({ type: String })
  @IsString()
  @IsNotEmpty()
  @MaxLength(MAX_SEALED_REACTION_CHARS)
  sealed: string;
}
