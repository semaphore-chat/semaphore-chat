import { Module } from '@nestjs/common';
import { FileUploadService } from './file-upload.service';
import { FileUploadController } from './file-upload.controller';
import { uploadStorage } from './upload-storage';
import { MulterModule } from '@nestjs/platform-express';
import { ConfigModule, ConfigService } from '@nestjs/config';
import { RolesModule } from '@/roles/roles.module';
import { DatabaseModule } from '@/database/database.module';
import { StorageModule } from '@/storage/storage.module';
import { StorageQuotaModule } from '@/storage-quota/storage-quota.module';
import { LivekitModule } from '@/livekit/livekit.module';
import { ThumbnailService } from '@/file/thumbnail.service';
import { ThumbnailBackfillService } from '@/file/thumbnail-backfill.service';
import { MediaDimensionsService } from '@/file/media-dimensions.service';
import { MAX_FILE_SIZE_BYTES } from '@/common/constants/storage-limits.constant';
import { encryptedAttachmentMaxBytes } from '@/common/utils/encrypted-upload.utils';
import { InstanceModule } from '@/instance/instance.module';

@Module({
  controllers: [FileUploadController],
  providers: [
    FileUploadService,
    ThumbnailService,
    ThumbnailBackfillService,
    MediaDimensionsService,
  ],
  exports: [FileUploadService],
  imports: [
    MulterModule.registerAsync({
      imports: [ConfigModule],
      useFactory: (configService: ConfigService) => ({
        storage: uploadStorage(
          configService.get<string>('FILE_UPLOAD_DEST') || './uploads',
        ),
        // Browsers send a non-ASCII file name as plain UTF-8 in the multipart
        // `filename` parameter; the default decodes it as Latin-1.
        defParamCharset: 'utf8',
        limits: {
          // The highest the instance's own limit can be set, plus room for an
          // encrypted attachment; the service checks the exact one.
          fileSize: encryptedAttachmentMaxBytes(MAX_FILE_SIZE_BYTES),
        },
      }),
      inject: [ConfigService],
    }),
    ConfigModule,
    DatabaseModule,
    RolesModule,
    StorageModule,
    StorageQuotaModule,
    LivekitModule,
    InstanceModule,
  ],
})
export class FileUploadModule {}
