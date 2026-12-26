/**
 * A clip an app made itself: the `REPLAY_CLIP` upload and `POST
 * /livekit/clips`, which makes it a clip and posts it.
 */
import { RbacActions } from '@prisma/client';
import { randomUUID } from 'crypto';
import { mkdtemp, readFile, rm } from 'fs/promises';
import { tmpdir } from 'os';
import { join } from 'path';
import { DatabaseService } from '@/database/database.service';
import { FileUploadService } from '@/file-upload/file-upload.service';
import { FileService } from '@/file/file.service';
import { ClipUploadService } from '@/livekit/clip-upload.service';
import { runFfmpeg } from '@/livekit/ffmpeg-exec';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/** The private steps of registering that a test stands in for. */
type Steps = {
  checkFile: () => Promise<unknown>;
  localCopy: () => Promise<unknown>;
};
type Transaction = (...args: unknown[]) => Promise<unknown>;

type Who = 'owner' | 'maker' | 'friend' | 'outsider';

describe('Uploaded clips (e2e)', () => {
  let f: AuthzFixture<Who>;
  let dir: string;
  let previousDest: string | undefined;
  /** A community with a voice channel where `maker` may capture. */
  let communityId: string;
  let voice: string;
  let text: string;
  const videos = {} as Record<string, Buffer>;

  const MB = 1024 * 1024;

  /** A small video made by ffmpeg; `sound` adds that codec's sound track. */
  async function make(
    name: string,
    options: {
      seconds?: number;
      video?: string[];
      sound?: string | null;
      tracks?: number;
      format?: string;
      rate?: number;
    } = {},
  ) {
    const {
      seconds = 2,
      video = ['-c:v', 'libx264', '-pix_fmt', 'yuv420p'],
      sound = 'libopus',
      tracks = 1,
      format = 'mp4',
      rate = 10,
    } = options;
    const out = join(dir, `${name}.${format}`);
    const audio = sound
      ? ['-f', 'lavfi', '-i', `sine=duration=${Math.min(seconds, 5)}`]
      : [];
    const maps = ['-map', '0:v'];
    for (let i = 0; i < (sound ? tracks : 0); i++) maps.push('-map', '1:a');
    await runFfmpeg(
      [
        '-v',
        'error',
        '-f',
        'lavfi',
        '-i',
        `color=size=64x64:rate=${rate}:duration=${seconds}`,
        ...audio,
        ...maps,
        ...video,
        ...(sound ? ['-c:a', sound, '-strict', '-2'] : []),
        '-f',
        format,
        out,
      ],
      { timeoutMs: 60_000 },
    );
    videos[name] = await readFile(out);
  }

  /** The file with its movie header (version 0 `mvhd`) saying `seconds`. */
  function withHeaderSeconds(file: Buffer, seconds: number) {
    const copy = Buffer.from(file);
    const box = copy.indexOf('mvhd');
    expect(copy[box + 4]).toBe(0);
    const timescale = copy.readUInt32BE(box + 16);
    copy.writeUInt32BE(seconds * timescale, box + 20);
    return copy;
  }

  beforeAll(async () => {
    previousDest = process.env.FILE_UPLOAD_DEST;
    dir = await mkdtemp(join(tmpdir(), 'clip-upload-'));
    process.env.FILE_UPLOAD_DEST = dir;
    f = await authzFixture('clip-upload', [
      'owner',
      'maker',
      'friend',
      'outsider',
    ]);
    await make('good');
    await make('aac', { sound: 'aac' });
    await make('silent', { sound: null });
    await make('vp9', { video: ['-c:v', 'libvpx-vp9'] });
    await make('twoSounds', { tracks: 2 });
    // Twenty-one minutes of one frame a second: small, and over the length
    await make('long', { seconds: 1260, rate: 1, sound: null });
    // The longest an app keeps
    await make('twentyMinutes', { seconds: 1200, rate: 1, sound: null });
    await make('ac3', { sound: 'ac3' });
    // A timecode makes a data track beside the video and the sound
    await make('dataTrack', {
      video: [
        '-c:v',
        'libx264',
        '-pix_fmt',
        'yuv420p',
        '-timecode',
        '00:00:00:00',
      ],
    });
    // The same twenty-one minutes, with a movie header that says five seconds
    videos.shortHeader = withHeaderSeconds(videos.long, 5);

    const community = await f.community();
    communityId = community.id;
    text = community.generalChannel;
    voice = (
      await f.db.channel.create({
        data: { communityId, name: 'voice', type: 'VOICE' },
      })
    ).id;
    await f.join(communityId, 'maker', 'friend');
    // Members may capture by default; `friend` is denied it here
    await f.db.channelPermissionOverwrite.create({
      data: {
        channelId: voice,
        targetType: 'MEMBER',
        userId: f.id.friend,
        deny: [RbacActions.CAPTURE_REPLAY],
      },
    });
  }, 120_000);

  afterAll(async () => {
    await f.app.close();
    if (previousDest === undefined) delete process.env.FILE_UPLOAD_DEST;
    else process.env.FILE_UPLOAD_DEST = previousDest;
    await rm(dir, { recursive: true, force: true });
  });

  const upload = (
    who: Who,
    body: Buffer = videos.good,
    { type = 'video/mp4', resourceType = 'REPLAY_CLIP' } = {},
  ) =>
    f
      .http()
      .post('/api/file-upload')
      .set('Authorization', f.bearer(who))
      .field('resourceType', resourceType)
      .attach('file', body, { filename: 'clip.mp4', contentType: type });

  const uploaded = async (who: Who, body?: Buffer) =>
    ((await upload(who, body).expect(201)).body as { id: string }).id;

  const steps = () => f.app.get<ClipUploadService, Steps>(ClipUploadService);
  const register = (who: Who, body: Record<string, unknown>) =>
    f
      .http()
      .post('/api/livekit/clips')
      .set('Authorization', f.bearer(who))
      .send({ hasVoices: false, ...body });

  type Registered = {
    id: string;
    fileId: string;
    messageId?: string;
    notPosted?: string;
  };

  const used = async (who: Who) =>
    Number(
      (await f.db.user.findUniqueOrThrow({ where: { id: f.id[who] } }))
        .storageUsedBytes,
    );
  const clipsOf = (fileId: string) =>
    f.db.replayClip.findMany({ where: { fileId } });
  const messagesWith = (fileId: string) =>
    f.db.message.findMany({ where: { attachments: { some: { fileId } } } });
  const dm = async (who: Who, ...others: Who[]) =>
    (
      (
        await f
          .http()
          .post('/api/direct-messages')
          .set('Authorization', f.bearer(who))
          .send({ userIds: others.map((o) => f.id[o]) })
          .expect(201)
      ).body as { id: string }
    ).id;

  it('tells apps it takes uploaded clips', async () => {
    const res = await f.http().get('/api/instance/settings/public').expect(200);

    // Level 2 added clip uploads; later levels keep them.
    expect((res.body as { apiLevel: number }).apiLevel).toBeGreaterThanOrEqual(
      2,
    );
  });

  it('makes a named library clip with a picture, counted and deletable', async () => {
    const before = await used('maker');
    const fileId = await uploaded('maker');

    const res = await register('maker', {
      fileId,
      channelId: voice,
      name: ' Last corner: won? ',
      hasVoices: true,
    }).expect(201);

    expect(res.body).toMatchObject({
      fileId,
      channelId: voice,
      name: 'Last corner: won?',
      filename: 'Last corner. won_.mp4',
      durationSeconds: 2,
      hasVoices: true,
      hasThumbnail: true,
      isPublic: false,
      sizeBytes: videos.good.length,
    });
    expect((res.body as Registered).messageId).toBeUndefined();
    const listed = await f
      .http()
      .get('/api/livekit/clips')
      .set('Authorization', f.bearer('maker'))
      .expect(200);
    expect(listed.body).toContainEqual(
      expect.objectContaining({ fileId, hasVoices: true }),
    );
    expect(await used('maker')).toBe(before + videos.good.length);
    await f
      .http()
      .get(`/api/file/${fileId}`)
      .set('Authorization', f.bearer('maker'))
      .expect(200);

    await f
      .http()
      .delete(`/api/livekit/clips/${(res.body as Registered).id}`)
      .set('Authorization', f.bearer('maker'))
      .expect(200);

    expect(await used('maker')).toBe(before);
    expect(await f.db.file.findUnique({ where: { id: fileId } })).toBeNull();
  });

  it('takes a clip of twenty minutes', async () => {
    const fileId = await uploaded('maker', videos.twentyMinutes);

    const res = await register('maker', { fileId }).expect(201);

    expect(res.body).toMatchObject({ durationSeconds: 1200 });
  });

  // Made by the desktop app's recorder: 1 s chosen, 3.5 s before it hidden
  it('lists the length that plays of a clip with an edit list', async () => {
    const body = await readFile(join(__dirname, 'fixtures/clip-edit-list.mp4'));
    const fileId = await uploaded('maker', body);

    const res = await register('maker', { fileId }).expect(201);

    expect(res.body).toMatchObject({ durationSeconds: 1, hasThumbnail: true });
    // It ends before the second the picture is normally taken at
    await f
      .http()
      .get(`/api/file/${fileId}/thumbnail`)
      .set('Authorization', f.bearer('maker'))
      .expect(200);
  });

  it.each(['aac', 'silent'])('takes the %s file', async (name) => {
    const fileId = await uploaded('maker', videos[name]);

    const res = await register('maker', { fileId }).expect(201);

    expect(res.body).toMatchObject({ hasVoices: false, channelId: null });
    expect((res.body as { filename: string }).filename).toMatch(
      /^replay-\d+\.mp4$/,
    );
  });

  it('posts to a channel once, however often it is asked', async () => {
    const fileId = await uploaded('maker');
    const body = {
      fileId,
      channelId: voice,
      destination: 'channel',
      targetChannelId: text,
    };

    const [first, twin] = await Promise.all([
      register('maker', body).expect(201),
      register('maker', body).expect(201),
    ]);
    const again = await register('maker', body).expect(201);

    const posted = first.body as Registered;
    expect(posted.messageId).toEqual(expect.any(String));
    expect(posted.notPosted).toBeUndefined();
    for (const res of [twin, again]) {
      expect(res.body).toMatchObject({
        id: posted.id,
        messageId: posted.messageId,
      });
    }
    expect(await clipsOf(fileId)).toHaveLength(1);
    const messages = await messagesWith(fileId);
    expect(messages.map((m) => [m.id, m.channelId])).toEqual([
      [posted.messageId, text],
    ]);
    await f
      .http()
      .get(`/api/file/${fileId}`)
      .set('Authorization', f.bearer('friend'))
      .expect(200);

    // Deleted: asking again does not bring the message back
    await f
      .http()
      .delete(`/api/messages/${posted.messageId}`)
      .set('Authorization', f.bearer('maker'))
      .expect(204);
    const after = await register('maker', body).expect(201);
    expect((after.body as Registered).messageId).toBeUndefined();
    expect((after.body as Registered).notPosted).toBeUndefined();
    expect(await messagesWith(fileId)).toHaveLength(0);
  });

  it('makes one clip when two requests save at the same moment', async () => {
    const fileId = await uploaded('maker');
    // Both are past the file check before either saves
    let arrived = 0;
    let both!: () => void;
    const together = new Promise<void>((resolve) => (both = resolve));
    const spy = jest
      .spyOn(steps(), 'checkFile')
      .mockImplementation(async () => {
        if (++arrived === 2) both();
        await together;
        return { seconds: 2, thumbnailPath: null };
      });
    try {
      const [first, twin] = await Promise.all([
        register('maker', { fileId }).expect(201),
        register('maker', { fileId }).expect(201),
      ]);
      expect((twin.body as Registered).id).toBe((first.body as Registered).id);
    } finally {
      spy.mockRestore();
    }

    expect(await clipsOf(fileId)).toHaveLength(1);
  });

  it('posts to a DM', async () => {
    const group = await dm('maker', 'friend');
    const fileId = await uploaded('maker');

    const res = await register('maker', {
      fileId,
      destination: 'dm',
      targetDirectMessageGroupId: group,
    }).expect(201);

    const messages = await messagesWith(fileId);
    expect(messages.map((m) => [m.id, m.directMessageGroupId])).toEqual([
      [(res.body as Registered).messageId, group],
    ]);
  });

  it('keeps the clip in the library when slow mode refuses the post', async () => {
    const slow = (
      await f.db.channel.create({
        data: {
          communityId,
          name: 'slow',
          type: 'TEXT',
          slowmodeSeconds: 600,
        },
      })
    ).id;
    await f.db.message.create({
      data: {
        channelId: slow,
        authorId: f.id.maker,
        sentAt: new Date(),
      },
    });
    const fileId = await uploaded('maker');

    const res = await register('maker', {
      fileId,
      destination: 'channel',
      targetChannelId: slow,
    }).expect(201);

    expect((res.body as Registered).notPosted).toMatch(/Slowmode/);
    expect((res.body as Registered).messageId).toBeUndefined();
    expect(await clipsOf(fileId)).toHaveLength(1);
  });

  it('refuses someone else’s upload, like a missing one', async () => {
    const fileId = await uploaded('maker');

    const theirs = await register('friend', { fileId }).expect(404);
    const missing = await register('friend', { fileId: randomUUID() }).expect(
      404,
    );
    // The instance owner too
    await register('owner', { fileId }).expect(404);
    // The one answer after which an app may send the file again
    expect((theirs.body as { errorCode: string }).errorCode).toBe(
      'CLIP_UPLOAD_NOT_FOUND',
    );

    expect((theirs.body as { message: string }).message).toBe(
      (missing.body as { message: string }).message,
    );
    expect(await clipsOf(fileId)).toHaveLength(0);
  });

  it('refuses a file that was not uploaded as a clip', async () => {
    const res = await upload('maker', videos.good, {
      resourceType: 'MESSAGE_ATTACHMENT',
    }).expect(201);

    await register('maker', {
      fileId: (res.body as { id: string }).id,
    }).expect(404);
  });

  it('refuses an upload that is not an MP4 video', async () => {
    const before = await used('maker');
    await upload('maker', Buffer.from('not a video at all')).expect(422);
    await upload('maker', videos.good, { type: 'video/webm' }).expect(422);
    expect(await used('maker')).toBe(before);
  });

  it.each([
    ['garbage behind an MP4 header', 'garbage'],
    ['a VP9 video', 'vp9'],
    ['two sound tracks', 'twoSounds'],
    ['twenty-one minutes', 'long'],
    ['twenty-one minutes behind a header saying five seconds', 'shortHeader'],
    ['an AC-3 sound track', 'ac3'],
    ['a data track', 'dataTrack'],
  ])('refuses %s as a clip and releases the upload', async (_, name) => {
    const before = await used('maker');
    const body =
      name === 'garbage'
        ? Buffer.concat([
            Buffer.from('\0\0\0\x18ftypisom', 'latin1'),
            Buffer.alloc(2000, 7),
          ])
        : videos[name];
    const fileId = await uploaded('maker', body);

    await register('maker', { fileId }).expect(422);

    expect(await clipsOf(fileId)).toHaveLength(0);
    expect(await used('maker')).toBe(before);
    await register('maker', { fileId }).expect(404);
  });

  it('refuses voices in a file without sound', async () => {
    const fileId = await uploaded('maker', videos.silent);

    await register('maker', { fileId, hasVoices: true }).expect(422);

    // The request was wrong, not the file: the upload is still there
    await register('maker', { fileId }).expect(201);
  });

  it('keeps the first name and voices mark on a repeat, and says so', async () => {
    const fileId = await uploaded('maker');
    await register('maker', { fileId, name: 'first' }).expect(201);

    const res = await register('maker', {
      fileId,
      name: 'second',
      hasVoices: true,
    }).expect(201);

    expect(res.body).toMatchObject({ name: 'first', hasVoices: false });
  });

  /** What deleting the upload itself does: file marked, storage given back. */
  const release = (fileId: string) =>
    f.app.get(FileUploadService).remove(fileId, f.id.maker);

  it('gives the storage back once when the file was already released', async () => {
    const before = await used('maker');
    await uploaded('maker');
    const fileId = await uploaded('maker');
    const res = await register('maker', { fileId }).expect(201);
    await release(fileId);

    await f
      .http()
      .delete(`/api/livekit/clips/${(res.body as Registered).id}`)
      .set('Authorization', f.bearer('maker'))
      .expect(200);

    expect(await used('maker')).toBe(before + videos.good.length);
  });

  it('makes no clip of an upload released just before it is saved', async () => {
    const fileId = await uploaded('maker');
    const db: { $transaction: Transaction } = f.app.get(DatabaseService);
    const transaction = db.$transaction.bind(db) as Transaction;
    const spy = jest
      .spyOn(db, '$transaction')
      .mockImplementationOnce(async (...args) => {
        await release(fileId);
        return transaction(...args);
      });
    try {
      await register('maker', { fileId }).expect(404);
    } finally {
      spy.mockRestore();
    }

    expect(await clipsOf(fileId)).toHaveLength(0);
  });

  it('answers not found when the upload is released while it is read', async () => {
    const fileId = await uploaded('maker');
    const spy = jest
      .spyOn(steps(), 'localCopy')
      .mockImplementationOnce(async () => {
        await release(fileId);
        return { path: join(dir, 'gone.mp4'), remove: async () => {} };
      });
    try {
      await register('maker', { fileId }).expect(404);
    } finally {
      spy.mockRestore();
    }
  });

  it('does not attach a clip upload that is not a clip yet', async () => {
    const fileId = await uploaded('maker');
    const send = () =>
      f
        .http()
        .post('/api/messages')
        .set('Authorization', f.bearer('maker'))
        .send({
          channelId: text,
          spans: [{ type: 'PLAINTEXT', text: 'look' }],
          attachments: [fileId],
        });

    await send().expect(403);
    await register('maker', { fileId }).expect(201);
    await send().expect(201);
  });

  it.each([
    { hasVoices: undefined },
    { hasVoices: 'yes' },
    { name: 'a\nb' },
    { destination: 'everywhere' },
    { destination: 'channel' },
    { destination: 'dm' },
    { channelId: 'nope' },
  ])('refuses the request %j', async (bad) => {
    const fileId = await uploaded('maker');

    await register('maker', { fileId, ...bad }).expect(400);

    expect(await clipsOf(fileId)).toHaveLength(0);
  });

  it('refuses an upload over the server’s limit or the quota', async () => {
    const before = await used('maker');
    const settings = await f.db.instanceSettings.findFirstOrThrow();
    const big = Buffer.concat([videos.good, Buffer.alloc(2 * MB)]);
    await f.db.instanceSettings.update({
      where: { id: settings.id },
      data: { maxFileSizeBytes: MB },
    });
    try {
      const refused = await upload('maker', big).expect(413);
      expect((refused.body as { message: string }).message).toMatch(
        /maximum size/,
      );
    } finally {
      await f.db.instanceSettings.update({
        where: { id: settings.id },
        data: { maxFileSizeBytes: settings.maxFileSizeBytes },
      });
    }

    const user = await f.db.user.findUniqueOrThrow({
      where: { id: f.id.maker },
    });
    await f.db.user.update({
      where: { id: user.id },
      data: { storageQuotaBytes: before + 100 },
    });
    try {
      await upload('maker').expect(413);
    } finally {
      await f.db.user.update({
        where: { id: user.id },
        data: { storageQuotaBytes: user.storageQuotaBytes },
      });
    }
    expect(await used('maker')).toBe(before);
  });

  it('needs the right to capture in the voice channel', async () => {
    const fileId = await uploaded('friend');

    // No CAPTURE_REPLAY
    await register('friend', { fileId, channelId: voice }).expect(403);
    // Not a voice channel, or no such channel
    const mine = await uploaded('maker');
    await register('maker', { fileId: mine, channelId: text }).expect(403);
    await register('maker', { fileId: mine, channelId: randomUUID() }).expect(
      403,
    );

    expect(await clipsOf(fileId)).toHaveLength(0);
    expect(await clipsOf(mine)).toHaveLength(0);
  });

  it('needs the right to post where it is sent', async () => {
    const group = await dm('friend', 'owner');
    const locked = (
      await f.db.channel.create({
        data: { communityId, name: 'locked', type: 'TEXT' },
      })
    ).id;
    await f.db.channelPermissionOverwrite.create({
      data: {
        channelId: locked,
        targetType: 'MEMBER',
        userId: f.id.maker,
        deny: [RbacActions.ATTACH_FILES],
      },
    });
    const fileId = await uploaded('maker');

    const inChannel = await register('maker', {
      fileId,
      destination: 'channel',
      targetChannelId: locked,
    }).expect(403);
    const inDm = await register('maker', {
      fileId,
      destination: 'dm',
      targetDirectMessageGroupId: group,
    }).expect(403);
    const gone = await register('maker', {
      fileId,
      destination: 'channel',
      targetChannelId: randomUUID(),
    }).expect(404);
    for (const res of [inChannel, inDm, gone]) {
      expect((res.body as { errorCode: string }).errorCode).toBe(
        'CLIP_DESTINATION_REFUSED',
      );
    }

    expect(await clipsOf(fileId)).toHaveLength(0);
    expect(await messagesWith(fileId)).toHaveLength(0);
  });

  it('refuses a removed member and a banned one', async () => {
    const community = await f.community();
    const room = (
      await f.db.channel.create({
        data: { communityId: community.id, name: 'room', type: 'VOICE' },
      })
    ).id;
    await f.join(community.id, 'friend', 'outsider');
    const removed = await uploaded('friend');
    const banned = await uploaded('outsider');
    await f
      .http()
      .delete(`/api/membership/community/${community.id}/user/${f.id.friend}`)
      .set('Authorization', f.bearer('owner'))
      .expect(204);
    await f
      .http()
      .post(`/api/moderation/ban/${community.id}/${f.id.outsider}`)
      .set('Authorization', f.bearer('owner'))
      .send({})
      .expect(200);

    for (const [who, fileId] of [
      ['friend', removed],
      ['outsider', banned],
    ] as const) {
      await register(who, { fileId, channelId: room }).expect(403);
      await register(who, {
        fileId,
        destination: 'channel',
        targetChannelId: community.generalChannel,
      }).expect(403);
      expect(await clipsOf(fileId)).toHaveLength(0);
    }
  });

  it('releases an upload nobody registered, and keeps a registered one', async () => {
    const before = await used('maker');
    const idle = await uploaded('maker');
    const kept = await uploaded('maker');
    await register('maker', { fileId: kept }).expect(201);
    await f.db.file.updateMany({
      where: { id: { in: [idle, kept] } },
      data: { uploadedAt: new Date(Date.now() - 8 * 24 * 60 * 60 * 1000) },
    });

    await f.app.get(FileService).releaseUnusedUploads();

    const deleted = async (id: string) =>
      (await f.db.file.findUniqueOrThrow({ where: { id } })).deletedAt !== null;
    expect(await deleted(idle)).toBe(true);
    expect(await deleted(kept)).toBe(false);
    expect(await used('maker')).toBe(before + videos.good.length);
    await register('maker', { fileId: idle }).expect(404);
  });
});
