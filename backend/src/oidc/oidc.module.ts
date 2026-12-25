import { Logger, Module } from '@nestjs/common';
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

export function createOidcClient(config: ConfigService): OidcClient {
  const allowInsecure =
    config.get<string>('OIDC_ALLOW_INSECURE_HTTP') === 'true';
  if (allowInsecure) {
    new Logger('OidcModule').warn(
      'OIDC_ALLOW_INSECURE_HTTP is on: providers over plain http or on a loopback address are allowed, so the client secret, codes and tokens can travel unencrypted. For tests and closed networks only.',
    );
  }
  return new OidcClient(createProviderFetch({ allowInsecure }), allowInsecure);
}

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
      useFactory: createOidcClient,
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
