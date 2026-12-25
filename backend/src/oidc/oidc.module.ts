import { Module } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { DatabaseModule } from '@/database/database.module';
import { InstanceService } from '@/instance/instance.service';
import { OidcClient } from './oidc-client';
import { OidcSettingsController } from './oidc-settings.controller';
import { OidcSettingsService } from './oidc-settings.service';
import { createProviderFetch } from './provider-fetch';

@Module({
  imports: [DatabaseModule],
  // InstanceService here too: InstanceModule imports this module
  providers: [
    InstanceService,
    OidcSettingsService,
    {
      provide: OidcClient,
      inject: [ConfigService],
      useFactory: (config: ConfigService) => {
        const allowInsecure =
          config.get<string>('OIDC_ALLOW_INSECURE_HTTP') === 'true';
        return new OidcClient(
          createProviderFetch({ allowInsecure }),
          allowInsecure,
        );
      },
    },
  ],
  controllers: [OidcSettingsController],
  exports: [OidcClient, OidcSettingsService],
})
export class OidcModule {}
