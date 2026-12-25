import { Module } from '@nestjs/common';
import { AuthModule } from '@/auth/auth.module';
import { DatabaseModule } from '@/database/database.module';
import { RedisModule } from '@/redis/redis.module';
import { UserModule } from '@/user/user.module';
import { OidcFlowStore } from './oidc-flow.store';
import { OidcSignInService } from './oidc-sign-in.service';
import { OidcController } from './oidc.controller';
import { OidcModule } from './oidc.module';

// Apart from OidcModule: InstanceModule imports that one, and AuthModule
// imports InstanceModule
@Module({
  imports: [AuthModule, DatabaseModule, OidcModule, RedisModule, UserModule],
  providers: [OidcFlowStore, OidcSignInService],
  controllers: [OidcController],
})
export class OidcSignInModule {}
