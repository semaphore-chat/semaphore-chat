import { Module } from '@nestjs/common';
import { SoundboardController } from './soundboard.controller';
import { SoundboardService } from './soundboard.service';
import { DatabaseModule } from '@/database/database.module';
import { RolesModule } from '@/roles/roles.module';
import { FileUploadModule } from '@/file-upload/file-upload.module';
import { VoicePresenceModule } from '@/voice-presence/voice-presence.module';
import { LivekitCoreModule } from '@/livekit/livekit-core.module';
import { RedisModule } from '@/redis/redis.module';
import { SoundboardPlayService } from './soundboard-play.service';
import { EntranceSoundSettingsService } from './entrance-sound-settings.service';
import { EntranceSoundService } from './entrance-sound.service';

@Module({
  imports: [
    DatabaseModule,
    RolesModule,
    FileUploadModule,
    VoicePresenceModule,
    LivekitCoreModule,
    RedisModule,
  ],
  controllers: [SoundboardController],
  providers: [
    SoundboardService,
    SoundboardPlayService,
    EntranceSoundSettingsService,
    EntranceSoundService,
  ],
  exports: [SoundboardService],
})
export class SoundboardModule {}
