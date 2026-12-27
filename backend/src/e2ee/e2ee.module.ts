import { Module } from '@nestjs/common';
import { AuthModule } from '@/auth/auth.module';
import { DatabaseModule } from '@/database/database.module';
import { InstanceModule } from '@/instance/instance.module';
import { OidcModule } from '@/oidc/oidc.module';
import { WebsocketModule } from '@/websocket/websocket.module';
import { E2eeController } from './e2ee.controller';
import { E2eeOnGuard } from './e2ee.guard';
import { E2eeService } from './e2ee.service';

@Module({
  imports: [
    DatabaseModule,
    InstanceModule,
    AuthModule,
    OidcModule,
    WebsocketModule,
  ],
  controllers: [E2eeController],
  providers: [E2eeService, E2eeOnGuard],
  exports: [E2eeService],
})
export class E2eeModule {}
