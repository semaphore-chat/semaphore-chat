import { FileUploadService } from '@/file-upload/file-upload.service';
import { HttpException } from '@nestjs/common';
import * as request from 'supertest';
import { DatabaseService } from '@/database/database.service';
import {
  parseOptions,
  releaseOldProfilePictures,
} from '@/scripts/orphaned-files';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';

/** Replacing or clearing a profile picture deletes the previous file. */
describe('Profile picture files (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let userId: string;
  let token: string;

  const TINY_PNG = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    'base64',
  );
  const { hold, waitBlocked } = lockHarness(() => db);
  const http = () => request(app.getHttpServer());
  const auth = () => `Bearer ${token}`;

  const upload = async (resourceType = 'USER_AVATAR') => {
    const res = await http()
      .post('/api/file-upload')
      .set('Authorization', auth())
      .field('resourceType', resourceType)
      .field('resourceId', userId)
      .attach('file', TINY_PNG, {
        filename: 'me.png',
        contentType: 'image/png',
      })
      .expect(201);
    return (res.body as { id: string }).id;
  };
  const patch = (body: Record<string, string | null>) =>
    http().patch('/api/users/profile').set('Authorization', auth()).send(body);
  const deleted = async (id: string) =>
    (await db.file.findUniqueOrThrow({ where: { id } })).deletedAt !== null;
  const me = () => db.user.findUniqueOrThrow({ where: { id: userId } });
  const usage = async () => Number((await me()).storageUsedBytes);

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
  });

  beforeEach(async () => {
    await resetDatabase(app);
    await seedInstanceInvite(app);
    const creds = { username: 'pictures', password: 'Password123!' };
    userId = (await registerUser(app, creds)).id;
    token = (await loginUser(app, creds.username, creds.password)).accessToken;
  });

  afterAll(async () => {
    await app.close();
  });

  it.each([
    ['avatar', 'USER_AVATAR'],
    ['banner', 'USER_BANNER'],
  ])('deletes the previous %s when replaced', async (field, type) => {
    const first = await upload(type);
    await patch({ [field]: first }).expect(200);
    const second = await upload(type);
    await patch({ [field]: second }).expect(200);

    expect(await deleted(first)).toBe(true);
    expect(await deleted(second)).toBe(false);
    expect(await usage()).toBe(TINY_PNG.length);
    await http()
      .get(`/api/file/${first}`)
      .set('Authorization', auth())
      .expect(404);
    await http()
      .get(`/api/file/${second}`)
      .set('Authorization', auth())
      .expect(200);
  });

  it.each([[''], [null]])(
    'deletes the avatar when cleared with %p',
    async (value) => {
      const first = await upload();
      await patch({ avatar: first }).expect(200);
      await patch({ avatar: value }).expect(200);

      expect((await me()).avatarUrl).toBeNull();
      expect(await deleted(first)).toBe(true);
      expect(await usage()).toBe(0);
    },
  );

  it('keeps the file when the same id is sent again or left out', async () => {
    const first = await upload();
    await patch({ avatar: first }).expect(200);
    await patch({ avatar: first }).expect(200);
    await patch({ bio: 'hello' }).expect(200);

    expect(await deleted(first)).toBe(false);
  });

  it.each([
    [
      'a community picture',
      async (fileId: string) => {
        await db.community.create({
          data: { name: 'Uses it', avatar: fileId },
        });
      },
    ],
    [
      'a clip',
      async (fileId: string) => {
        await db.replayClip.create({
          data: { userId, fileId, durationSeconds: 1 },
        });
      },
    ],
    [
      'a message attachment',
      async (fileId: string) => {
        const community = await db.community.create({
          data: { name: 'Has message' },
        });
        const channel = await db.channel.create({
          data: { name: 'c', communityId: community.id },
        });
        await db.message.create({
          data: {
            channelId: channel.id,
            authorId: userId,
            sentAt: new Date(),
            attachments: { create: { fileId, position: 0 } },
          },
        });
      },
    ],
    [
      'an emoji',
      async (fileId: string) => {
        const community = await db.community.create({
          data: { name: 'Has emoji' },
        });
        await db.customEmoji.create({
          data: {
            name: 'me',
            communityId: community.id,
            fileId,
          },
        });
      },
    ],
    [
      'a soundboard sound',
      async (fileId: string) => {
        const community = await db.community.create({
          data: { name: 'Has sound' },
        });
        await db.soundboardSound.create({
          data: {
            name: 'me',
            communityId: community.id,
            fileId,
          },
        });
      },
    ],
    [
      'another profile',
      async (fileId: string) => {
        const other = await registerUser(app, {
          username: 'other',
          password: 'Password123!',
        });
        await db.user.update({
          where: { id: other.id },
          data: { bannerUrl: fileId },
        });
      },
    ],
  ])('keeps a file that is still used by %s', async (_, use) => {
    const first = await upload();
    await patch({ avatar: first }).expect(200);
    await use(first);
    await patch({ avatar: '' }).expect(200);

    expect(await deleted(first)).toBe(false);
  });

  it('keeps a picture the user did not upload', async () => {
    const other = await registerUser(app, {
      username: 'other',
      password: 'Password123!',
    });
    const theirs = await upload();
    await db.file.update({
      where: { id: theirs },
      data: { uploadedById: other.id },
    });
    await db.user.update({
      where: { id: userId },
      data: { avatarUrl: theirs },
    });
    await patch({ avatar: '' }).expect(200);

    expect(await deleted(theirs)).toBe(false);
  });

  const holdUser = () =>
    hold(
      (tx) => tx.$queryRaw`
        SELECT "id" FROM "User" WHERE "id" = ${userId} FOR UPDATE`,
    );
  /** Deletes an upload of theirs: the status an HTTP caller would get. */
  const remove = (id: string) =>
    app
      .get(FileUploadService)
      .remove(id, userId)
      .then(
        () => 200,
        (error: HttpException) => error.getStatus(),
      );

  it.each([['a profile save'], ['another delete']])(
    'settles storage when a file is deleted during %s',
    async (other) => {
      const first = await upload();
      await upload();
      await patch({ avatar: first }).expect(200);

      const blocker = holdUser();
      await blocker.locked;
      const one =
        other === 'a profile save'
          ? patch({ avatar: '' }).then((res) => res.status)
          : remove(first);
      await waitBlocked(1);
      const two = remove(first);
      await waitBlocked(2);
      await blocker.release();

      expect(await one).toBe(200);
      expect(await two).toBe(404);
      expect(await usage()).toBe(TINY_PNG.length);
    },
  );

  it('saves a profile after waiting more than 5 s for the user row', async () => {
    const blocker = holdUser();
    await blocker.locked;
    const save = patch({ bio: 'patient' }).then((res) => res.status);
    await waitBlocked(1);
    await new Promise((resolve) => setTimeout(resolve, 6000));
    await blocker.release();

    expect(await save).toBe(200);
  }, 20_000);

  it('replaces a deleted picture while the clean-up job removes its row', async () => {
    const [first, second] = [await upload(), await upload()];
    await patch({ avatar: first }).expect(200);
    expect(await remove(first)).toBe(200);

    // Stops the save while it has the user row
    const blocker = hold(
      (tx) => tx.$queryRaw`
        SELECT "id" FROM "File" WHERE "id" = ${second} FOR UPDATE`,
    );
    await blocker.locked;
    const save = patch({ avatar: second }).then((res) => res.status);
    await waitBlocked(1);
    const cleanUp = db.file.delete({ where: { id: first } }).then(() => 'ok');
    await waitBlocked(2);
    await blocker.release();

    expect(await Promise.all([save, cleanUp])).toEqual([200, 'ok']);
  });

  it.each([['the save'], ['the script']])(
    'the orphaned files script against a profile save, %s first',
    async (first) => {
      const old = await upload();
      await db.file.update({
        where: { id: old },
        data: { uploadedAt: new Date(Date.now() - 30 * 24 * 60 * 60 * 1000) },
      });
      const save = () => patch({ avatar: old }).then((res) => res.status);
      const script = () =>
        releaseOldProfilePictures(db, parseOptions(['--delete']), () => {});

      const blocker = holdUser();
      await blocker.locked;
      let saved: Promise<number>;
      let ran: Promise<void>;
      if (first === 'the save') {
        saved = save();
        await waitBlocked(1);
        ran = script();
      } else {
        ran = script();
        await waitBlocked(1);
        saved = save();
      }
      await waitBlocked(2);
      await blocker.release();
      await ran;

      const kept = first === 'the save';
      expect(await saved).toBe(kept ? 200 : 403);
      expect(await deleted(old)).toBe(!kept);
      expect((await me()).avatarUrl).toBe(kept ? old : null);
      expect(await usage()).toBe(kept ? TINY_PNG.length : 0);
    },
  );

  it('leaves one live file after two updates at once', async () => {
    const [first, second, third] = [
      await upload(),
      await upload(),
      await upload(),
    ];
    await patch({ avatar: first }).expect(200);

    const blocker = hold(
      (tx) => tx.$queryRaw`
        SELECT "id" FROM "User" WHERE "id" = ${userId} FOR UPDATE`,
    );
    await blocker.locked;
    const updates = [
      patch({ avatar: second }).then((res) => res.status),
      patch({ avatar: third }).then((res) => res.status),
    ];
    await waitBlocked(2);
    await blocker.release();
    expect(await Promise.all(updates)).toEqual([200, 200]);

    const current = (await me()).avatarUrl!;
    const live = await db.file.findMany({
      where: { uploadedById: userId, deletedAt: null },
    });
    expect(live.map((f) => f.id)).toEqual([current]);
    expect(await usage()).toBe(TINY_PNG.length);
  });

  it('the orphaned files script lists old unused pictures, and deletes them only when asked', async () => {
    const [old, current, recent] = [
      await upload(),
      await upload(),
      await upload(),
    ];
    // As left behind by an earlier version
    await db.user.update({
      where: { id: userId },
      data: { avatarUrl: current },
    });
    await db.file.updateMany({
      where: { id: { in: [old, current] } },
      data: { uploadedAt: new Date(Date.now() - 30 * 24 * 60 * 60 * 1000) },
    });
    const lines: string[] = [];
    const go = (args: string[]) =>
      releaseOldProfilePictures(db, parseOptions(args), (line) =>
        lines.push(line),
      );

    await go([]);
    expect(lines.join('\n')).toContain(old);
    expect(lines.join('\n')).not.toContain(current);
    expect(await deleted(old)).toBe(false);

    await go(['--delete']);
    expect(await deleted(old)).toBe(true);
    expect(await deleted(current)).toBe(false);
    expect(await deleted(recent)).toBe(false);
    expect(await usage()).toBe(2 * TINY_PNG.length);
  });
});
