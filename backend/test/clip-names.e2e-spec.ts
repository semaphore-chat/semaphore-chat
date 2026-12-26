/**
 * Naming clips: rename your own (the download follows), not someone else's,
 * bad names, and a clip from before names.
 */
import { randomUUID } from 'crypto';
import { mkdirSync, writeFileSync } from 'fs';
import * as path from 'path';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

describe('Clip names (e2e)', () => {
  let f: AuthzFixture<'owner' | 'other'>;

  beforeAll(async () => {
    f = await authzFixture('clip-names', ['owner', 'other']);
  });

  afterAll(async () => {
    await f.app.close();
  });

  /** A clip as one captured before clips had names. */
  async function oldClip() {
    const dir = path.resolve('uploads/replays', f.id.owner);
    mkdirSync(dir, { recursive: true });
    const storagePath = path.join(dir, `replay-${randomUUID()}.mp4`);
    writeFileSync(storagePath, 'clip');
    const file = await f.db.file.create({
      data: {
        filename: 'replay-1766000000000.mp4',
        mimeType: 'video/mp4',
        fileType: 'VIDEO',
        size: 4,
        checksum: 'e2e',
        uploadedById: f.id.owner,
        resourceType: 'REPLAY_CLIP',
        fileUserId: f.id.owner,
        storagePath,
      },
    });
    const clip = await f.db.replayClip.create({
      data: { userId: f.id.owner, fileId: file.id, durationSeconds: 5 },
    });
    return { clipId: clip.id, fileId: file.id };
  }

  const rename = (who: 'owner' | 'other', clipId: string, name: unknown) =>
    f
      .http()
      .put(`/api/livekit/clips/${clipId}`)
      .set('Authorization', f.bearer(who))
      .send({ name });

  const mine = async (clipId: string) =>
    (
      (
        await f
          .http()
          .get('/api/livekit/clips')
          .set('Authorization', f.bearer('owner'))
          .expect(200)
      ).body as { id: string }[]
    ).find((clip) => clip.id === clipId);

  it('lists a clip from before names', async () => {
    const { clipId } = await oldClip();

    expect(await mine(clipId)).toMatchObject({
      name: null,
      filename: 'replay-1766000000000.mp4',
      hasThumbnail: false,
    });
  });

  it('renames the owner’s clip, and the download takes the name', async () => {
    const { clipId, fileId } = await oldClip();

    const renamed = await rename('owner', clipId, ' Last corner: won? ').expect(
      200,
    );

    expect(renamed.body).toMatchObject({
      name: 'Last corner: won?',
      filename: 'Last corner. won_.mp4',
    });
    const download = await f
      .http()
      .get(`/api/file/${fileId}`)
      .set('Authorization', f.bearer('owner'))
      .expect(200);
    expect(download.headers['content-disposition']).toContain(
      'filename="Last corner. won_.mp4"',
    );
  });

  it('a clip that is already posted keeps the file name it was posted with', async () => {
    const { clipId, fileId } = await oldClip();
    const { generalChannel } = await f.community();
    await f.db.message.create({
      data: {
        channelId: generalChannel,
        authorId: f.id.owner,
        sentAt: new Date(),
        attachments: { create: { fileId, position: 0 } },
      },
    });

    const renamed = await rename('owner', clipId, 'New title').expect(200);

    expect(renamed.body).toMatchObject({
      name: 'New title',
      filename: 'replay-1766000000000.mp4',
    });
    expect(
      await f.db.file.findUniqueOrThrow({ where: { id: fileId } }),
    ).toMatchObject({ filename: 'replay-1766000000000.mp4' });
  });

  it('refuses someone else’s rename', async () => {
    const { clipId } = await oldClip();

    await rename('other', clipId, 'Mine now').expect(404);

    expect(await mine(clipId)).toMatchObject({ name: null });
  });

  it.each(['', '  ', 'x'.repeat(101), 'a\nb', 'gpj‮exe', null])(
    'refuses the name %j',
    async (name) => {
      const { clipId } = await oldClip();

      await rename('owner', clipId, name).expect(400);

      expect(await mine(clipId)).toMatchObject({ name: null });
    },
  );
});
