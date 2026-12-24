import { randomUUID } from 'crypto';
import { FileType, Prisma, ResourceType } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { FileService } from '@/file/file.service';
import {
  createE2eApp,
  E2eApp,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';

/**
 * The daily release of message uploads that no message ever took: everything
 * that can point at a file keeps it.
 */
describe('Releasing unused uploads (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let files: FileService;
  let userId: string;
  let communityId: string;
  let channelId: string;
  const { hold, waitBlocked } = lockHarness(() => db);

  const DAY = 24 * 60 * 60 * 1000;

  async function upload(
    options: {
      ageDays?: number;
      resourceType?: ResourceType;
      id?: string;
    } = {},
  ) {
    const {
      ageDays = 8,
      resourceType = ResourceType.MESSAGE_ATTACHMENT,
      id = randomUUID(),
    } = options;
    await db.file.create({
      data: {
        id,
        filename: 'f.bin',
        mimeType: 'application/octet-stream',
        fileType: FileType.OTHER,
        size: 10,
        checksum: 'x',
        uploadedById: userId,
        uploadedAt: new Date(Date.now() - ageDays * DAY),
        resourceType,
        storagePath: `/tmp/unused-uploads/${id}`,
      },
    });
    await db.user.update({
      where: { id: userId },
      data: { storageUsedBytes: { increment: 10 } },
    });
    return id;
  }

  const message = (data: Partial<Prisma.MessageUncheckedCreateInput> = {}) =>
    db.message.create({ data: { channelId, authorId: userId, ...data } });

  const released = async (fileId: string) =>
    (await db.file.findUniqueOrThrow({ where: { id: fileId } })).deletedAt !==
    null;
  const used = async () =>
    Number(
      (await db.user.findUniqueOrThrow({ where: { id: userId } }))
        .storageUsedBytes,
    );

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    files = app.get(FileService);
  });

  beforeEach(async () => {
    await resetDatabase(app);
    await seedInstanceInvite(app);
    userId = (
      await registerUser(app, {
        username: 'uu-user',
        password: 'Password123!',
      })
    ).id;
    communityId = (await db.community.create({ data: { name: 'uploads' } })).id;
    channelId = (
      await db.channel.create({
        data: { name: 'general', communityId, type: 'TEXT' },
      })
    ).id;
  });

  afterAll(async () => {
    await app.close();
  });

  it('releases a week-old upload no message took, and returns the quota', async () => {
    const pending = await message({ pendingAttachments: 1 });
    const orphan = await upload();
    const forMessage = await upload();
    await db.file.update({
      where: { id: forMessage },
      data: { fileMessageId: pending.id },
    });

    await files.releaseUnusedUploads();

    expect(await released(orphan)).toBe(true);
    expect(await released(forMessage)).toBe(true);
    expect(await used()).toBe(0);
  });

  it('keeps uploads younger than seven days', async () => {
    const recent = await upload({ ageDays: 6.9 });

    await files.releaseUnusedUploads();

    expect(await released(recent)).toBe(false);
    expect(await used()).toBe(10);
  });

  it('keeps every other kind of file', async () => {
    const others: string[] = [];
    for (const resourceType of Object.values(ResourceType)) {
      if (resourceType === ResourceType.MESSAGE_ATTACHMENT) continue;
      others.push(await upload({ resourceType }));
    }

    await files.releaseUnusedUploads();

    for (const fileId of others) expect(await released(fileId)).toBe(false);
  });

  it('keeps everything something points at', async () => {
    const kept: Record<string, string> = {};
    const next = async (use: string) => (kept[use] = await upload());

    // On a message: plain, a removed one, a thread reply, a webhook's, and
    // another person's
    const parent = await message();
    const webhook = await db.webhook.create({
      data: {
        channelId,
        name: 'hook',
        tokenHash: randomUUID(),
        avatarUrl: `https://chat.example/api/file/${await next('webhook avatar')}`,
      },
    });
    for (const [use, data] of Object.entries({
      message: {},
      removed: { deletedAt: new Date() },
      reply: { parentMessageId: parent.id },
      'webhook post': { authorId: null, webhookId: webhook.id },
      "another author's": { authorId: null },
    })) {
      const target = await message(data);
      await db.messageAttachment.create({
        data: { messageId: target.id, fileId: await next(use) },
      });
    }
    await db.replayClip.create({
      data: { userId, fileId: await next('clip'), durationSeconds: 5 },
    });
    await db.customEmoji.create({
      data: {
        communityId,
        name: 'blob',
        fileId: await next('emoji'),
        createdBy: userId,
      },
    });
    await db.soundboardSound.create({
      data: { communityId, name: 'horn', fileId: await next('sound') },
    });
    await db.user.update({
      where: { id: userId },
      data: {
        avatarUrl: await next('avatar'),
        bannerUrl: await next('banner'),
      },
    });
    await db.community.update({
      where: { id: communityId },
      data: {
        avatar: await next('community avatar'),
        banner: await next('community banner'),
      },
    });
    const orphan = await upload();

    await files.releaseUnusedUploads();

    for (const [use, fileId] of Object.entries(kept)) {
      expect([use, await released(fileId)]).toEqual([use, false]);
    }
    expect(await released(orphan)).toBe(true);
  });

  it('works through more than one batch', async () => {
    const orphans: string[] = [];
    for (let i = 0; i < 205; i++) orphans.push(await upload());

    await files.releaseUnusedUploads();

    expect(
      await db.file.count({
        where: { id: { in: orphans }, deletedAt: null },
      }),
    ).toBe(0);
    expect(await used()).toBe(0);
  });

  it('keeps a file attached after it was picked', async () => {
    const target = await message();
    const fileId = await upload();
    const original = db.$transaction.bind(db) as (
      ...args: unknown[]
    ) => Promise<unknown>;
    const spy = jest
      .spyOn(db, '$transaction')
      .mockImplementationOnce(async (...args: unknown[]) => {
        await db.messageAttachment.create({
          data: { messageId: target.id, fileId },
        });
        return original(...args);
      });

    await files.releaseUnusedUploads();
    spy.mockRestore();

    expect(await released(fileId)).toBe(false);
    expect(await used()).toBe(10);
  });

  it('waits for an attach under way, and keeps the file', async () => {
    const target = await message();
    const fileId = await upload();
    // What an attach holds before it commits
    const attach = hold(async (tx) => {
      await tx.messageAttachment.create({
        data: { messageId: target.id, fileId },
      });
      await tx.$queryRaw`SELECT "id" FROM "File" WHERE "id" = ${fileId} FOR SHARE`;
    });
    await attach.locked;
    const sweep = files.releaseUnusedUploads();
    await waitBlocked(1);
    await attach.release();
    await sweep;

    expect(await released(fileId)).toBe(false);
    expect(await used()).toBe(10);
  });
});
