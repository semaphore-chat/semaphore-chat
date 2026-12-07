import { Module } from '@nestjs/common';
import { ConfigModule } from '@nestjs/config';
import { ScheduleModule } from '@nestjs/schedule';
import { AuthModule } from '../auth/auth.module';
import { DatabaseModule } from '@/database/database.module';
import { StorageModule } from '@/storage/storage.module';
import { StorageQuotaModule } from '@/storage-quota/storage-quota.module';
import { WebsocketModule } from '@/websocket/websocket.module';
import { VoicePresenceModule } from '@/voice-presence/voice-presence.module';
import { LivekitCoreModule } from './livekit-core.module';
import { LivekitAccessService } from './livekit-access.service';
import { RedisModule } from '@/redis/redis.module';
import { LivekitReplayService } from './livekit-replay.service';
import { ReplaySegmentsService } from './replay-segments.service';
import { ClipLibraryService } from './clip-library.service';
import { FfmpegService } from './ffmpeg.service';
import { FfmpegProvider } from './providers/ffmpeg.provider';
import { EgressClientProvider } from './providers/egress-client.provider';
import { LivekitController } from './livekit.controller';
import { LivekitWebhookController } from './livekit-webhook.controller';
import { UserModule } from '@/user/user.module';
import { RolesModule } from '@/roles/roles.module';
import { ThumbnailService } from '@/file/thumbnail.service';
import { MediaDimensionsService } from '@/file/media-dimensions.service';
import { ReplayPassthroughService } from './replay-passthrough.service';
import { ReplayRecorderEventsService } from './replay-recorder-events.service';
import { ReplayWorkerMetricsService } from './replay-worker-metrics.service';
import { ReplayClipFinalizeProcessor } from './replay-clip-finalize.processor';
import { ReplayClipCopyProcessor } from './replay-clip-copy.processor';
import { ReplayClipOutcomeService } from './replay-clip-outcome.service';

@Module({
  imports: [
    ConfigModule,
    ScheduleModule.forRoot(),
    AuthModule,
    DatabaseModule,
    RedisModule,
    StorageModule,
    StorageQuotaModule,
    WebsocketModule,
    UserModule,
    RolesModule,
    // Clip messages are created via CLIP_MESSAGE_CREATE domain events handled
    // by the messages module, so no MessagesModule import is needed here.
    // VoicePresence no longer imports this module (it emits VOICE_USER_LEFT
    // events instead), so this is a plain downward dependency.
    VoicePresenceModule,
    LivekitCoreModule,
  ],
  controllers: [LivekitController, LivekitWebhookController],
  providers: [
    LivekitAccessService,
    LivekitReplayService,
    ReplaySegmentsService,
    ClipLibraryService,
    FfmpegService,
    FfmpegProvider,
    EgressClientProvider,
    ThumbnailService,
    MediaDimensionsService,
    ReplayPassthroughService,
    ReplayRecorderEventsService,
    ReplayClipFinalizeProcessor,
    ReplayClipCopyProcessor,
    ReplayClipOutcomeService,
    ReplayWorkerMetricsService,
  ],
  exports: [
    LivekitCoreModule,
    LivekitAccessService,
    LivekitReplayService,
    ClipLibraryService,
    FfmpegProvider,
  ],
})
export class LivekitModule {}
