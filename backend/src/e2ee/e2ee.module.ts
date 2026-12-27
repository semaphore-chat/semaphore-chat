import { Module } from '@nestjs/common';
import { AuthModule } from '@/auth/auth.module';
import { DatabaseModule } from '@/database/database.module';
import { InstanceModule } from '@/instance/instance.module';
import { OidcModule } from '@/oidc/oidc.module';
import { WebsocketModule } from '@/websocket/websocket.module';
import { E2eeController } from './e2ee.controller';
import { E2eeOnGuard } from './e2ee.guard';
import { E2eeKeysController } from './e2ee-keys.controller';
import { E2eeKeysService } from './e2ee-keys.service';
import { E2eeRecordsController } from './e2ee-records.controller';
import { E2eeRecordsService } from './e2ee-records.service';
import { E2eeService } from './e2ee.service';

@Module({
  imports: [
    DatabaseModule,
    InstanceModule,
    AuthModule,
    OidcModule,
    WebsocketModule,
  ],
  controllers: [E2eeController, E2eeKeysController, E2eeRecordsController],
  providers: [E2eeService, E2eeKeysService, E2eeRecordsService, E2eeOnGuard],
  exports: [E2eeService],
})
export class E2eeModule {}
