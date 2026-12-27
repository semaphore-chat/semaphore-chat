import { Exclude, Transform } from 'class-transformer';
import { RegistrationMode, InstanceSettings } from '@prisma/client';
import { ApiHideProperty, ApiProperty } from '@nestjs/swagger';
import { RegistrationModeValues } from '@/common/enums/swagger-enums';

/**
 * Instance settings response DTO with BigInt converted to Number for JSON serialization
 */
export class InstanceSettingsResponseDto implements InstanceSettings {
  id: string;
  name: string;
  description: string | null;
  @ApiProperty({ enum: RegistrationModeValues, enumName: 'RegistrationMode' })
  registrationMode: RegistrationMode;
  createdAt: Date;
  updatedAt: Date;

  @Transform(({ value }) => (value ? Number(value) : 0))
  @ApiProperty({ type: 'integer', format: 'int64' })
  defaultStorageQuotaBytes: bigint;

  @Transform(({ value }) => (value ? Number(value) : 0))
  @ApiProperty({ type: 'integer', format: 'int64' })
  maxFileSizeBytes: bigint;

  // VAPID public key is exposed so clients can subscribe to push notifications
  vapidPublicKey: string | null;

  @ApiHideProperty()
  @Exclude()
  vapidPrivateKey: string | null;

  vapidSubject: string | null;

  /** Read-only here: PATCH instance/settings can't change it. */
  passwordSignIn: boolean;

  /** A signed-in device may show a code that signs another one in. */
  deviceLinkSignIn: boolean;

  /** Encrypted direct messages are available. */
  encryptedDms: boolean;

  constructor(partial: Partial<InstanceSettingsResponseDto>) {
    Object.assign(this, partial);
  }
}
