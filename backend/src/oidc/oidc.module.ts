import { Module } from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { DatabaseModule } from '@/database/database.module';
import { RedisModule } from '@/redis/redis.module';
import { InstanceService } from '@/instance/instance.service';
import { OidcApprovalService } from './oidc-approval.service';
import { OidcClient } from './oidc-client';
import { OidcFlowStore } from './oidc-flow.store';
import { OidcSettingsController } from './oidc-settings.controller';
import { OidcSettingsService } from './oidc-settings.service';
import { createProviderFetch } from './provider-fetch';

@Module({
  imports: [DatabaseModule, RedisModule],
  // InstanceService here too: InstanceModule imports this module
  providers: [
    InstanceService,
    OidcSettingsService,
    OidcFlowStore,
    OidcApprovalService,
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
  exports: [
    OidcApprovalService,
    OidcClient,
    OidcFlowStore,
    OidcSettingsService,
  ],
})
export class OidcModule {}
