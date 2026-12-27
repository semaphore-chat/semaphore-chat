import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ForbiddenException, PayloadTooLargeException } from '@nestjs/common';
import { Readable } from 'stream';
import { FileType, ResourceType, StorageType } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { StorageService } from '@/storage/storage.service';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import { ThumbnailService } from '@/file/thumbnail.service';
import { MediaDimensionsService } from '@/file/media-dimensions.service';
import { InstanceService } from '@/instance/instance.service';
import type { UserEntity } from '@/user/dto/user-response.dto';
import { FileUploadService } from './file-upload.service';

jest.mock('./validators/resource-type-file.validator');

describe('FileUploadService encrypted attachments', () => {
  let service: FileUploadService;
  let databaseService: Mocked<DatabaseService>;
  let storageService: Mocked<StorageService>;
  let storageQuotaService: Mocked<StorageQuotaService>;
  let thumbnailService: Mocked<ThumbnailService>;
  let mediaDimensionsService: Mocked<MediaDimensionsService>;
  let instanceService: Mocked<InstanceService>;

  const user = {
    id: 'user-123',
    username: 'testuser',
    email: 'test@example.com',
  } as unknown as UserEntity;

  const file: Express.Multer.File = {
    fieldname: 'file',
    originalname: 'photo.png',
    encoding: '7bit',
    mimetype: 'image/png',
    size: 1024,
    destination: '/tmp',
    filename: 'encrypted-123',
    path: '/tmp/encrypted-123',
    buffer: Buffer.from('ciphertext'),
    stream: null as never,
  };

  beforeEach(async () => {
    const { unit, unitRef } =
      await TestBed.solitary(FileUploadService).compile();
    service = unit;
    databaseService = unitRef.get(DatabaseService);
    storageService = unitRef.get(StorageService);
    storageQuotaService = unitRef.get(StorageQuotaService);
    thumbnailService = unitRef.get(ThumbnailService);
    mediaDimensionsService = unitRef.get(MediaDimensionsService);
    instanceService = unitRef.get(InstanceService);

    jest.clearAllMocks();
    storageService.getDefaultStorageType.mockReturnValue(StorageType.LOCAL);
    storageService.createReadStream.mockImplementation(
      () => Readable.from([Buffer.from('ciphertext')]) as never,
    );
    storageService.deleteFile.mockResolvedValue(undefined);
    storageQuotaService.canUploadFile.mockResolvedValue({
      canUpload: true,
    } as never);
    storageQuotaService.reserveStorage.mockResolvedValue(true);
    storageQuotaService.decrementUserStorage.mockResolvedValue(undefined);
    mediaDimensionsService.read.mockResolvedValue(null);
    thumbnailService.generateImageThumbnail.mockResolvedValue(null);
    thumbnailService.generateVideoThumbnail.mockResolvedValue(null);
    databaseService.file.create.mockResolvedValue({
      id: 'file-1',
      filename: 'file',
      mimeType: 'application/octet-stream',
      fileType: FileType.OTHER,
      size: 1024,
      checksum: 'abc',
      uploadedById: user.id,
      uploadedAt: new Date(),
      deletedAt: null,
      resourceType: ResourceType.ENCRYPTED_ATTACHMENT,
      fileUserId: null,
      fileCommunityId: null,
      fileMessageId: null,
      storageType: StorageType.LOCAL,
      storagePath: '/tmp/encrypted-123',
      thumbnailPath: null,
    } as never);
  });

  it('refuses an encrypted upload while the instance setting is off', async () => {
    instanceService.getSettings.mockResolvedValue({
      encryptedDms: false,
    } as never);
    await expect(
      service.uploadFile(
        file,
        { resourceType: ResourceType.ENCRYPTED_ATTACHMENT },
        user,
      ),
    ).rejects.toMatchObject({
      response: { errorCode: 'E2EE_OFF' },
    });
    expect(storageService.deleteFile).toHaveBeenCalledWith(
      '/tmp/encrypted-123',
    );
    expect(databaseService.file.create).not.toHaveBeenCalled();
  });

  it('stores it as opaque octet-stream named file, checking no type or image data', async () => {
    instanceService.getSettings.mockResolvedValue({
      encryptedDms: true,
    } as never);
    const result = await service.uploadFile(
      file,
      { resourceType: ResourceType.ENCRYPTED_ATTACHMENT },
      user,
    );
    expect(result).toMatchObject({
      filename: 'file',
      mimeType: 'application/octet-stream',
      fileType: FileType.OTHER,
    });
    expect(databaseService.file.create).toHaveBeenCalledWith({
      data: expect.objectContaining({
        filename: 'file',
        mimeType: 'application/octet-stream',
        fileType: FileType.OTHER,
        width: null,
        height: null,
        resourceType: ResourceType.ENCRYPTED_ATTACHMENT,
      }),
    });
    expect(storageQuotaService.canUploadFile).toHaveBeenCalledWith(
      user.id,
      file.size,
      true,
    );
    expect(mediaDimensionsService.read).not.toHaveBeenCalled();
    expect(thumbnailService.generateImageThumbnail).not.toHaveBeenCalled();
    expect(thumbnailService.generateVideoThumbnail).not.toHaveBeenCalled();
    expect(storageService.deleteFile).not.toHaveBeenCalled();
  });

  it('refuses an encrypted upload aimed at a resource', async () => {
    instanceService.getSettings.mockResolvedValue({
      encryptedDms: true,
    } as never);
    await expect(
      service.uploadFile(
        file,
        {
          resourceType: ResourceType.ENCRYPTED_ATTACHMENT,
          resourceId: 'message-1',
        },
        user,
      ),
    ).rejects.toBeInstanceOf(ForbiddenException);
    expect(databaseService.file.create).not.toHaveBeenCalled();
  });

  it('refuses an upload over the quota', async () => {
    instanceService.getSettings.mockResolvedValue({
      encryptedDms: true,
    } as never);
    storageQuotaService.canUploadFile.mockResolvedValue({
      canUpload: false,
      message: 'Upload would exceed storage quota',
    } as never);
    await expect(
      service.uploadFile(
        file,
        { resourceType: ResourceType.ENCRYPTED_ATTACHMENT },
        user,
      ),
    ).rejects.toBeInstanceOf(PayloadTooLargeException);
    expect(storageService.deleteFile).toHaveBeenCalledWith(
      '/tmp/encrypted-123',
    );
  });
});
