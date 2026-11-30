import { Module } from '@nestjs/common';
import { VoicePresenceService } from './voice-presence.service';
import {
  VoicePresenceController,
  UserVoicePresenceController,
  DmVoicePresenceController,
} from './voice-presence.controller';
import { RedisModule } from '@/redis/redis.module';
import { WebsocketModule } from '@/websocket/websocket.module';
import { AuthModule } from '@/auth/auth.module';
import { UserModule } from '@/user/user.module';
import { RolesModule } from '@/roles/roles.module';
import { DatabaseModule } from '@/database/database.module';
import { LivekitCoreModule } from '@/livekit/livekit-core.module';
import { PushNotificationsModule } from '@/push-notifications/push-notifications.module';
import { VoicePresencePushController } from './voice-presence-push.controller';

@Module({
  imports: [
    RedisModule,
    WebsocketModule,
    AuthModule,
    UserModule,
    RolesModule,
    DatabaseModule,
    LivekitCoreModule,
    PushNotificationsModule,
  ],
  controllers: [
    VoicePresenceController,
    UserVoicePresenceController,
    DmVoicePresenceController,
    VoicePresencePushController,
  ],
  providers: [VoicePresenceService],
  exports: [VoicePresenceService],
})
export class VoicePresenceModule {}
