import { TestBed } from '@suites/unit';
import { ForbiddenException, NotFoundException } from '@nestjs/common';
import { DatabaseService } from '@/database/database.service';
import { createMockDatabase, type MockDatabaseService } from '@/test-utils';
import { EncryptedAttachmentStrategy } from './encrypted-attachment.strategy';

describe('EncryptedAttachmentStrategy', () => {
  let strategy: EncryptedAttachmentStrategy;
  let db: MockDatabaseService;

  beforeEach(async () => {
    db = createMockDatabase();
    const { unit } = await TestBed.solitary(EncryptedAttachmentStrategy)
      .mock(DatabaseService)
      .final(db)
      .compile();
    strategy = unit;
  });

  const attached = (over: Record<string, unknown> = {}) => ({
    directMessageGroupId: 'dm-1',
    deletedAt: null,
    attachments: [{ id: 'attachment-1' }],
    ...over,
  });

  it('refuses a poster who is no longer a member', async () => {
    db.message.findUnique.mockResolvedValue(attached({ authorId: 'poster' }));
    db.directMessageGroupMember.findUnique.mockResolvedValue(null);
    await expect(
      strategy.checkAccess('poster', 'msg-1', 'file-1'),
    ).rejects.toBeInstanceOf(ForbiddenException);
  });

  it('allows a member of the DM', async () => {
    db.message.findUnique.mockResolvedValue(attached());
    db.directMessageGroupMember.findUnique.mockResolvedValue({
      id: 'member-1',
    });
    await expect(
      strategy.checkAccess('member', 'msg-1', 'file-1'),
    ).resolves.toBe(true);
    expect(db.directMessageGroupMember.findUnique).toHaveBeenCalledWith({
      where: { groupId_userId: { groupId: 'dm-1', userId: 'member' } },
    });
  });

  it('refuses someone who is not a member', async () => {
    db.message.findUnique.mockResolvedValue(attached());
    db.directMessageGroupMember.findUnique.mockResolvedValue(null);
    await expect(
      strategy.checkAccess('stranger', 'msg-1', 'file-1'),
    ).rejects.toBeInstanceOf(ForbiddenException);
  });

  it('refuses a removed message, a missing message and a non-attached file', async () => {
    db.message.findUnique.mockResolvedValue(null);
    await expect(
      strategy.checkAccess('poster', 'msg-1', 'file-1'),
    ).rejects.toBeInstanceOf(NotFoundException);

    db.message.findUnique.mockResolvedValue(
      attached({ deletedAt: new Date() }),
    );
    await expect(
      strategy.checkAccess('poster', 'msg-1', 'file-1'),
    ).rejects.toBeInstanceOf(ForbiddenException);

    db.message.findUnique.mockResolvedValue(attached({ attachments: [] }));
    await expect(
      strategy.checkAccess('poster', 'msg-1', 'file-1'),
    ).rejects.toBeInstanceOf(ForbiddenException);

    db.message.findUnique.mockResolvedValue(
      attached({ directMessageGroupId: null }),
    );
    await expect(
      strategy.checkAccess('other', 'msg-1', 'file-1'),
    ).rejects.toBeInstanceOf(ForbiddenException);
  });
});
