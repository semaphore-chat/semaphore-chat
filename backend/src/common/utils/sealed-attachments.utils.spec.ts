import { ForbiddenException } from '@nestjs/common';
import { ResourceType } from '@prisma/client';
import {
  assertNoEncryptedAttachments,
  assertSealedFilesAttachable,
  SEALED_ATTACHMENT_MAX,
} from './attachable-files.utils';

describe('sealed attachment checks', () => {
  const db = { file: { count: jest.fn(), findMany: jest.fn() } };

  beforeEach(() => {
    jest.clearAllMocks();
  });

  it('asks nothing when there are no sealed attachments', async () => {
    await assertSealedFilesAttachable(db, 'user-1', []);
    expect(db.file.count).not.toHaveBeenCalled();
  });

  it('accepts own unattached encrypted attachments, at most 20 ids', async () => {
    db.file.count.mockResolvedValue(2);
    await assertSealedFilesAttachable(db, 'user-1', ['a', 'b', 'a']);
    expect(db.file.count).toHaveBeenCalledWith({
      where: {
        id: { in: ['a', 'b'] },
        uploadedById: 'user-1',
        deletedAt: null,
        resourceType: ResourceType.ENCRYPTED_ATTACHMENT,
        fileMessageId: null,
        messageAttachments: { none: {} },
      },
    });

    db.file.count.mockClear();
    await expect(
      assertSealedFilesAttachable(
        db,
        'user-1',
        Array.from({ length: SEALED_ATTACHMENT_MAX + 1 }, (_, i) => `f${i}`),
      ),
    ).rejects.toBeInstanceOf(ForbiddenException);
    expect(db.file.count).not.toHaveBeenCalled();
  });

  it('refuses another person, another file type or an already attached one', async () => {
    db.file.count.mockResolvedValue(1);
    await expect(
      assertSealedFilesAttachable(db, 'user-1', ['a', 'b']),
    ).rejects.toMatchObject({
      response: { errorCode: 'FILE_NOT_OWNED' },
    });
  });

  it('refuses non-string ids', async () => {
    await expect(
      assertSealedFilesAttachable(db, 'user-1', [{ not: 'x' }]),
    ).rejects.toBeInstanceOf(ForbiddenException);
    expect(db.file.count).not.toHaveBeenCalled();
  });

  it('refuses an encrypted attachment in a readable message', async () => {
    db.file.findMany.mockResolvedValue([{ id: 'f1' }]);
    await expect(
      assertNoEncryptedAttachments(db, ['f1']),
    ).rejects.toMatchObject({
      response: { errorCode: 'FILE_NOT_OWNED' },
    });
    db.file.findMany.mockResolvedValue([]);
    await expect(
      assertNoEncryptedAttachments(db, ['f1']),
    ).resolves.toBeUndefined();
  });
});
