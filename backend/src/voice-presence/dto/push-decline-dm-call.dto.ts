import { IsNotEmpty, IsString, MaxLength } from 'class-validator';
import { ApiProperty } from '@nestjs/swagger';

export class PushDeclineDmCallDto {
  @ApiProperty({
    description:
      'Signed decline token from the ring push payload (data.declineToken).',
  })
  @IsString()
  @IsNotEmpty()
  @MaxLength(1024)
  token: string;
}
