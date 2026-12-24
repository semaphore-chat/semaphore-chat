import { ApiProperty } from '@nestjs/swagger';

export class VapidPublicKeyResponseDto {
  publicKey: string | null;
  enabled: boolean;
}

export class PushStatusResponseDto {
  enabled: boolean;
  @ApiProperty({ type: 'integer' })
  subscriptionCount: number;
}

export class TestPushResponseDto {
  success: boolean;
  @ApiProperty({ type: 'integer' })
  sent: number;
  @ApiProperty({ type: 'integer' })
  failed: number;
  message: string;
}
