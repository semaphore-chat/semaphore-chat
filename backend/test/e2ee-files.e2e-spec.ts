import { randomBytes, randomUUID } from 'crypto';
import type Redis from 'ioredis';
import * as request from 'supertest';
import { io, Socket } from 'socket.io-client';
import { ClientEvents, ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { FileService } from '@/file/file.service';
import { ThumbnailService } from '@/file/thumbnail.service';
import { MediaDimensionsService } from '@/file/media-dimensions.service';
import { MessagePostService } from '@/messages/posting/message-post.service';
import { releaseMessageFiles } from '@/common/utils/file-release.utils';
import { Prisma } from '@prisma/client';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import {
  CapturingLogger,
  createE2eApp,
  E2eApp,
  loginUser,
  LoginResult,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';
import {
  b64,
  createDevice,
  createHeader,
  createRecord,
  createSeal,
  createSealedMessage,
  TestListBuilder,
  type TestDevice,
  type TestHeader,
} from './helpers/e2ee-list';

const password = 'Password123!';
const MiB = 1024 * 1024;

interface Person {
  id: string;
  session: LoginResult;
  device: TestDevice;
  list: TestListBuilder;
}

describe('Encrypted DMs: encrypted attachments (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let files: FileService;
  let url: string;
  let owner: LoginResult;
  let alice: Person;
  let bob: Person;
  let stranger: LoginResult;
  let dm: string;
  let generation: number;
  const logger = new CapturingLogger();
  const sockets: Socket[] = [];
  const { hold, waitBlocked } = lockHarness(() => db);

  const http = () => request(app.getHttpServer());
  const as = (who: LoginResult) => {
    const auth = `Bearer ${who.accessToken}`;
    return {
      get: (path: string) => http().get(path).set('Authorization', auth),
      post: (path: string, body: object = {}) =>
        http().post(path).set('Authorization', auth).send(body),
      patch: (path: string, body: object = {}) =>
        http().patch(path).set('Authorization', auth).send(body),
      delete: (path: string) => http().delete(path).set('Authorization', auth),
    };
  };
  const sessionOf = (who: LoginResult) =>
    JSON.parse(
      Buffer.from(who.accessToken.split('.')[1], 'base64url').toString('utf8'),
    ) as { sub: string; sid: string };
  const setting = (body: object) =>
    as(owner).patch('/api/instance/settings', body).expect(200);

  const register = (who: LoginResult, device: TestDevice) => {
    const { sub, sid } = sessionOf(who);
    return as(who).post('/api/e2ee/devices', {
      signKey: device.signKeyB64,
      sealKey: device.sealKeyB64,
      proof: b64(device.proofFor(sub, sid, 1)),
    });
  };

  async function newPerson(id: string, session: LoginResult): Promise<Person> {
    const device = createDevice();
    const list = new TestListBuilder(id, generation).first(device);
    await register(session, device).expect(200);
    await as(session)
      .post('/api/e2ee/lists', { entries: b64(list.build().bytes) })
      .expect(200);
    return { id, session, device, list };
  }

  const createDm = async (who: LoginResult, userIds: string[]) =>
    (
      (await as(who).post('/api/direct-messages', { userIds }).expect(201))
        .body as { id: string }
    ).id;

  async function nextRecord(who: Person, kind: 1 | 2) {
    const row = await db.dmEncryptionChange.findFirst({
      where: { directMessageGroupId: dm },
      orderBy: { number: 'desc' },
    });
    const newest = {
      number: row ? Number(row.number) : 0,
      hash: row ? Uint8Array.from(row.hash) : new Uint8Array(32),
    };
    const record = createRecord(who.device, {
      dm,
      user: who.id,
      number: newest.number + 1,
      previousHash: newest.hash,
      kind,
      members: kind === 1 ? [alice.id, bob.id] : [],
    });
    return record;
  }

  async function turn(who: Person, kind: 1 | 2) {
    const record = await nextRecord(who, kind);
    await as(who.session)
      .post(`/api/direct-messages/${dm}/encryption`, {
        records: [b64(record.bytes)],
      })
      .expect(200);
    return record;
  }

  const newestRow = () =>
    db.dmEncryptionChange.findFirstOrThrow({
      where: { directMessageGroupId: dm },
      orderBy: { number: 'desc' },
    });

  async function sendingKey(writer: Person = alice): Promise<TestHeader> {
    const record = await newestRow();
    const header = createHeader(writer.device, {
      dm,
      user: writer.id,
      record: {
        number: Number(record.number),
        hash: Uint8Array.from(record.hash),
      },
      members: [alice, bob].map((person) => ({
        user: person.id,
        head: person.list.build().head,
      })),
    });
    await as(writer.session)
      .post('/api/e2ee/keys', {
        dm,
        device: writer.device.id,
        header: b64(header.bytes),
        seals: [alice, bob].flatMap((person) =>
          [...person.list.active.values()].map((entry) => ({
            user: person.id,
            device: entry.device.id,
            sealed: b64(createSeal()),
          })),
        ),
      })
      .expect(200);
    return header;
  }

  function sealedMessage(
    key: TestHeader,
    over: { id?: string; revision?: number; text?: string } = {},
  ) {
    const id = over.id ?? randomUUID();
    const bytes = createSealedMessage({
      id,
      dm,
      user: alice.id,
      writer: alice.device,
      header: key,
      revision: over.revision ?? 0,
      body: {
        spans: [{ type: 'PLAINTEXT', text: over.text ?? 'readable words' }],
      },
    });
    return { id, bytes, sealed: b64(bytes) };
  }

  const sendDm = (who: Person, body: object) =>
    as(who.session).post('/api/messages/dm', {
      directMessageGroupId: dm,
      spans: [],
      attachments: [],
      ...body,
    });
  const sendSealed = (who: Person, sealed: string, over: object = {}) =>
    sendDm(who, { sealed, ...over });

  async function upload(
    who: LoginResult,
    buffer: Buffer,
    over: { filename?: string; contentType?: string } = {},
  ) {
    return http()
      .post('/api/file-upload')
      .set('Authorization', `Bearer ${who.accessToken}`)
      .field('resourceType', 'ENCRYPTED_ATTACHMENT')
      .attach('file', buffer, {
        filename: over.filename ?? 'blob.bin',
        contentType: over.contentType ?? 'image/png',
      });
  }

  async function uploaded(
    who: LoginResult,
    buffer: Buffer = randomBytes(128),
  ): Promise<string> {
    const res = await upload(who, buffer);
    expect(res.body).toMatchObject({ id: expect.any(String) as string });
    expect(res.status).toBe(201);
    return (res.body as { id: string }).id;
  }

  async function openChat(): Promise<TestHeader> {
    await turn(alice, 1);
    return sendingKey();
  }

  const refused = (
    res: { status: number; body: unknown },
    status: number,
    errorCode: ErrorCode,
  ) => {
    expect(res.body).toMatchObject({ errorCode });
    expect(res.status).toBe(status);
  };

  async function connect(who: LoginResult): Promise<Socket> {
    const client = io(url, {
      transports: ['websocket'],
      reconnection: false,
      auth: { token: who.accessToken, protocol: 2 },
    });
    sockets.push(client);
    await new Promise<void>((resolve, reject) => {
      client.once('connect', () => resolve());
      client.once('connect_error', reject);
    });
    return client;
  }
  const nextEvent = <T>(client: Socket, event: string) =>
    new Promise<T>((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new Error(`no ${event} event`)),
        5000,
      );
      client.once(event, (payload: T) => {
        clearTimeout(timer);
        resolve(payload);
      });
    });

  const used = async (userId: string = alice.id) =>
    Number(
      (await db.user.findUniqueOrThrow({ where: { id: userId } }))
        .storageUsedBytes,
    );
  const row = (fileId: string) => db.file.findUnique({ where: { id: fileId } });

  beforeAll(async () => {
    app = await createE2eApp({ logger });
    db = app.get(DatabaseService);
    files = app.get(FileService);
    await app.listen(0);
    url = (await app.getUrl()).replace('[::1]', 'localhost');
  });

  afterAll(async () => {
    await app.close();
  });

  beforeEach(async () => {
    logger.clear();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    await registerUser(app, { username: 'owner', password });
    const ids: string[] = [];
    for (const username of ['alice', 'bob', 'stranger']) {
      ids.push((await registerUser(app, { username, password })).id);
    }
    owner = await loginUser(app, 'owner', password);
    stranger = await loginUser(app, 'stranger', password);
    await setting({ encryptedDms: true });
    generation = Math.floor(Date.now() / 1000);
    alice = await newPerson(ids[0], await loginUser(app, 'alice', password));
    bob = await newPerson(ids[1], await loginUser(app, 'bob', password));
    dm = await createDm(alice.session, [bob.id]);
  });

  afterEach(() => {
    sockets.splice(0).forEach((socket) => socket.disconnect());
    jest.restoreAllMocks();
  });

  it('refuses an encrypted upload while the setting is off', async () => {
    await setting({ encryptedDms: false });
    refused(
      await upload(alice.session, randomBytes(32)),
      403,
      ErrorCode.E2EE_OFF,
    );
  }, 60_000);

  it('stores an opaque octet-stream named file, without sniffing, thumbnails or dimensions', async () => {
    const dimensions = jest.spyOn(app.get(MediaDimensionsService), 'read');
    const thumbnails = app.get(ThumbnailService);
    const imageThumb = jest.spyOn(thumbnails, 'generateImageThumbnail');
    const videoThumb = jest.spyOn(thumbnails, 'generateVideoThumbnail');
    const buffer = Buffer.from('not a png at all');
    const res = await upload(alice.session, buffer, {
      filename: 'photo.png',
      contentType: 'image/png',
    });
    expect(res.status).toBe(201);
    expect(res.body).toMatchObject({
      filename: 'file',
      mimeType: 'application/octet-stream',
      fileType: 'OTHER',
      hasThumbnail: false,
      width: null,
      height: null,
      resourceType: 'ENCRYPTED_ATTACHMENT',
    });
    const stored = await row((res.body as { id: string }).id);
    expect(stored).toMatchObject({
      filename: 'file',
      mimeType: 'application/octet-stream',
      fileType: 'OTHER',
      width: null,
      height: null,
      thumbnailPath: null,
      resourceType: 'ENCRYPTED_ATTACHMENT',
    });
    expect(dimensions).not.toHaveBeenCalled();
    expect(imageThumb).not.toHaveBeenCalled();
    expect(videoThumb).not.toHaveBeenCalled();
  }, 60_000);

  it('takes any declared type for an encrypted upload', async () => {
    const res = await upload(alice.session, randomBytes(64), {
      contentType: 'model/stl',
    });
    expect(res.status).toBe(201);
    expect(res.body).toMatchObject({ mimeType: 'application/octet-stream' });
  }, 60_000);

  it('gives a readable upload no room for encryption overhead', async () => {
    await setting({ maxFileSizeBytes: MiB });
    refused(
      await http()
        .post('/api/file-upload')
        .set('Authorization', `Bearer ${alice.session.accessToken}`)
        .field('resourceType', 'MESSAGE_ATTACHMENT')
        .attach('file', Buffer.alloc(MiB + 16, 7), {
          filename: 'a.txt',
          contentType: 'text/plain',
        }),
      413,
      ErrorCode.STORAGE_QUOTA_EXCEEDED,
    );
  }, 60_000);

  it('allows the upload limit plus encryption overhead, and no more', async () => {
    await setting({ maxFileSizeBytes: MiB });
    const allowed = MiB + 16 + 16;
    const ok = await upload(alice.session, Buffer.alloc(allowed, 7));
    expect(ok.status).toBe(201);
    refused(
      await upload(alice.session, Buffer.alloc(allowed + 1, 7)),
      413,
      ErrorCode.STORAGE_QUOTA_EXCEEDED,
    );
  }, 60_000);

  it('counts encrypted uploads against the storage quota', async () => {
    await db.user.update({
      where: { id: alice.id },
      data: { storageQuotaBytes: BigInt(1000), storageUsedBytes: BigInt(0) },
    });
    await uploaded(alice.session, Buffer.alloc(500, 1));
    expect(await used()).toBe(500);
    refused(
      await upload(alice.session, Buffer.alloc(600, 1)),
      413,
      ErrorCode.STORAGE_QUOTA_EXCEEDED,
    );
    expect(await used()).toBe(500);
  }, 60_000);

  it('takes encrypted files on a sealed post, answers no attachments, and tells the room', async () => {
    const key = await openChat();
    const toBob = await connect(bob.session);
    await toBob.timeout(5000).emitWithAck(ClientEvents.SUBSCRIBE_ALL);
    const f1 = await uploaded(alice.session, Buffer.alloc(300, 2));
    const f2 = await uploaded(alice.session, Buffer.alloc(200, 3));
    const message = sealedMessage(key);
    const heard = nextEvent<{ message: Record<string, unknown> }>(
      toBob,
      ServerEvents.NEW_DM,
    );
    const res = await sendSealed(alice, message.sealed, {
      attachments: [f1, f2],
    }).expect(201);
    expect(res.body).toMatchObject({
      id: message.id,
      attachments: [],
    });
    expect((await heard).message).toMatchObject({
      id: message.id,
      attachments: [],
    });
    expect(
      await db.messageAttachment.count({ where: { messageId: message.id } }),
    ).toBe(2);
    for (const fileId of [f1, f2]) {
      expect(await row(fileId)).toMatchObject({
        fileMessageId: message.id,
        deletedAt: null,
      });
    }
    const fromBob = await as(bob.session)
      .get(`/api/messages/${message.id}`)
      .expect(200);
    expect(fromBob.body).toMatchObject({ attachments: [] });
  }, 60_000);

  it('refuses unreadable attachment combinations on every writer', async () => {
    const key = await openChat();
    const readableFile = (
      await db.file.create({
        data: {
          filename: 'a.txt',
          mimeType: 'text/plain',
          fileType: 'DOCUMENT',
          size: 1,
          checksum: 'x',
          uploadedById: alice.id,
          resourceType: 'MESSAGE_ATTACHMENT',
          storagePath: `/tmp/${randomUUID()}`,
        },
      })
    ).id;
    refused(
      await sendSealed(alice, sealedMessage(key).sealed, {
        attachments: [readableFile],
      }),
      403,
      ErrorCode.FILE_NOT_OWNED,
    );

    const bobFile = await uploaded(bob.session);
    refused(
      await sendSealed(alice, sealedMessage(key).sealed, {
        attachments: [bobFile],
      }),
      403,
      ErrorCode.FILE_NOT_OWNED,
    );

    const encrypted = await uploaded(alice.session);
    refused(
      await sendSealed(alice, sealedMessage(key).sealed, {
        attachments: Array.from({ length: 21 }, () => encrypted),
      }),
      403,
      ErrorCode.FILE_NOT_OWNED,
    );

    await turn(alice, 2);
    const readable = await sendDm(alice, {
      spans: [{ type: 'PLAINTEXT', text: 'readable' }],
    }).expect(201);
    const readableId = (readable.body as { id: string }).id;
    refused(
      await sendDm(alice, {
        spans: [{ type: 'PLAINTEXT', text: 'readable' }],
        attachments: [encrypted],
      }),
      403,
      ErrorCode.FILE_NOT_OWNED,
    );
    refused(
      await as(alice.session).patch(`/api/messages/${readableId}`, {
        attachments: [encrypted],
      }),
      403,
      ErrorCode.FILE_NOT_OWNED,
    );
    await expect(
      app.get(MessagePostService).post({
        to: { directMessageGroupId: dm },
        by: { webhookId: randomUUID() },
        content: {
          kind: 'readable',
          spans: [{ type: 'PLAINTEXT', text: 'webhook' }],
          attachments: [encrypted],
        },
      }),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.FILE_NOT_OWNED },
    });
    await expect(
      app.get(MessagePostService).post({
        to: { parentMessageId: readableId },
        by: { userId: alice.id },
        content: {
          kind: 'readable',
          spans: [{ type: 'PLAINTEXT', text: 'reply' }],
          attachments: [encrypted],
        },
      }),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.FILE_NOT_OWNED },
    });
  }, 60_000);

  it('lets the poster and DM members download, always as an attachment; nobody else', async () => {
    const key = await openChat();
    const f1 = await uploaded(alice.session);
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed, { attachments: [f1] }).expect(201);

    for (const who of [alice.session, bob.session]) {
      const res = await as(who).get(`/api/file/${f1}`).expect(200);
      expect(res.headers['content-disposition']).toMatch(/^attachment;/);
      expect(res.headers['x-content-type-options']).toBe('nosniff');
    }
    expect(
      (await as(alice.session).get(`/api/file/${f1}/signed-url`)).status,
    ).toBe(200);
    for (const path of ['', '/metadata', '/signed-url']) {
      const res = await as(stranger).get(`/api/file/${f1}${path}`);
      expect([path, res.status]).toEqual([path, 403]);
    }

    const unattached = await uploaded(alice.session);
    for (const path of ['', '/metadata', '/signed-url']) {
      const res = await as(alice.session).get(`/api/file/${unattached}${path}`);
      expect([path, res.status]).toEqual([path, 403]);
    }
  }, 60_000);

  it('releases the files an edit removes, keeps them when left out, and adds none', async () => {
    const key = await openChat();
    const extra = await uploaded(alice.session);
    const baseline = await used();
    const f1 = await uploaded(alice.session, Buffer.alloc(300, 1));
    const f2 = await uploaded(alice.session, Buffer.alloc(200, 1));
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed, {
      attachments: [f1, f2],
    }).expect(201);

    const edit = (revision: number) =>
      sealedMessage(key, { id: message.id, revision });
    await as(alice.session)
      .patch(`/api/messages/${message.id}`, {
        sealed: edit(1).sealed,
        attachments: [f1],
      })
      .expect(200);
    expect((await row(f2))?.deletedAt).toBeInstanceOf(Date);
    expect((await row(f1))?.deletedAt).toBeNull();
    expect(await used()).toBe(baseline + 300);

    await as(alice.session)
      .patch(`/api/messages/${message.id}`, { sealed: edit(2).sealed })
      .expect(200);
    expect((await row(f1))?.deletedAt).toBeNull();

    refused(
      await as(alice.session).patch(`/api/messages/${message.id}`, {
        sealed: edit(3).sealed,
        attachments: [f1, extra],
      }),
      403,
      ErrorCode.FILE_NOT_OWNED,
    );
    expect((await row(extra))?.fileMessageId).toBeNull();

    await as(alice.session)
      .patch(`/api/messages/${message.id}`, {
        sealed: edit(3).sealed,
        attachments: [],
      })
      .expect(200);
    expect((await row(f1))?.deletedAt).toBeInstanceOf(Date);
    expect(await used()).toBe(baseline);
    expect(
      await db.messageAttachment.count({ where: { messageId: message.id } }),
    ).toBe(0);
  }, 60_000);

  it('frees both files on a message delete and a DM delete', async () => {
    const key = await openChat();
    const baseline = await used();
    const f1 = await uploaded(alice.session, Buffer.alloc(300, 1));
    const f2 = await uploaded(alice.session, Buffer.alloc(200, 1));
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed, {
      attachments: [f1, f2],
    }).expect(201);
    await as(alice.session).delete(`/api/messages/${message.id}`).expect(204);
    expect((await row(f1))?.deletedAt).toBeInstanceOf(Date);
    expect((await row(f2))?.deletedAt).toBeInstanceOf(Date);
    expect(await used()).toBe(baseline);

    const dmFiles = [
      await uploaded(alice.session, Buffer.alloc(100, 1)),
      await uploaded(alice.session, Buffer.alloc(100, 1)),
    ];
    const dmMessage = sealedMessage(key);
    await sendSealed(alice, dmMessage.sealed, {
      attachments: dmFiles,
    }).expect(201);
    // Whoever deletes a DM releases its messages' files first: the cascade
    // would drop the rows and leave the bytes and the quota behind
    await db.$transaction(async (tx) => {
      await releaseMessageFiles(
        tx,
        Prisma.sql`m."directMessageGroupId" = ${dm}`,
      );
      expect(
        await tx.file.count({
          where: { id: { in: dmFiles }, deletedAt: null },
        }),
      ).toBe(0);
      await tx.directMessageGroup.delete({ where: { id: dm } });
    });
    expect(await used()).toBe(baseline);
  }, 60_000);

  it('keeps the files of a deleted account’s messages, and frees its unattached ones', async () => {
    const key = await openChat();
    const attached = await uploaded(alice.session);
    const unused = await uploaded(alice.session);
    await sendSealed(alice, sealedMessage(key).sealed, {
      attachments: [attached],
    }).expect(201);
    await as(bob.session).get(`/api/file/${attached}`).expect(200);

    await as(owner).delete(`/api/users/admin/${alice.id}`).expect(200);

    expect((await row(attached))?.deletedAt).toBeNull();
    expect((await row(unused))?.deletedAt).toBeInstanceOf(Date);
    await as(bob.session).get(`/api/file/${attached}`).expect(200);
  }, 60_000);

  it('refuses a poster who left the DM, as for a readable attachment', async () => {
    const key = await openChat();
    const fileId = await uploaded(alice.session);
    await sendSealed(alice, sealedMessage(key).sealed, {
      attachments: [fileId],
    }).expect(201);
    await as(alice.session).get(`/api/file/${fileId}`).expect(200);

    await db.directMessageGroupMember.deleteMany({
      where: { groupId: dm, userId: alice.id },
    });

    await as(alice.session).get(`/api/file/${fileId}`).expect(403);
  }, 60_000);

  async function twoFiles(who: Person = alice) {
    return [await uploaded(who.session), await uploaded(who.session)];
  }

  // Message row free to lock at once: nothing holds it
  const messageFree = (id: string) =>
    db.$transaction(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "Message" WHERE "id" = ${id} FOR UPDATE NOWAIT`,
    );
  const holdUser = (userId: string) =>
    hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "User" WHERE "id" = ${userId} FOR NO KEY UPDATE`,
    );
  const sealedEdit = (
    who: Person,
    key: TestHeader,
    id: string,
    keep: string[],
  ) => {
    const bytes = createSealedMessage({
      id,
      dm,
      user: alice.id,
      writer: who.device,
      header: key,
      revision: 1,
      body: { spans: [{ type: 'PLAINTEXT', text: 'edited' }] },
    });
    return Promise.resolve(
      as(who.session)
        .patch(`/api/messages/${id}`, {
          sealed: b64(bytes),
          attachments: keep,
        })
        .then((res) => res),
    );
  };

  it('locks the author before the message when an edit drops a file', async () => {
    const key = await openChat();
    const [kept, dropped] = await twoFiles();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed, {
      attachments: [kept, dropped],
    }).expect(201);

    const held = holdUser(alice.id);
    await held.locked;
    const edit = sealedEdit(alice, key, message.id, [kept]);
    try {
      await waitBlocked(1);
      await messageFree(message.id);
    } finally {
      await held.release();
    }
    expect((await edit).status).toBe(200);
  }, 60_000);

  it('lets two devices of one author drop files from two messages at once', async () => {
    const second: Person = {
      ...alice,
      session: await loginUser(app, 'alice', password),
      device: createDevice(),
    };
    const { sub, sid } = sessionOf(second.session);
    await as(second.session)
      .post('/api/e2ee/devices', {
        signKey: second.device.signKeyB64,
        sealKey: second.device.sealKeyB64,
        proof: b64(second.device.proofFor(sub, sid, 1)),
        consent: b64(
          second.device.consentFor(alice.id, alice.list.build().identity, 1),
        ),
      })
      .expect(200);
    alice.list.add(alice.device, second.device);
    await as(alice.session)
      .post(`/api/e2ee/lists/${alice.id}/entries`, {
        generation,
        from: 2,
        entries: [b64(alice.list.entries[1])],
      })
      .expect(200);
    const key = await openChat();
    const secondKey = await sendingKey(second);

    const messages: { id: string; kept: string; dropped: string }[] = [];
    for (let i = 0; i < 2; i++) {
      const [kept, dropped] = await twoFiles();
      const message = sealedMessage(key);
      await sendSealed(alice, message.sealed, {
        attachments: [kept, dropped],
      }).expect(201);
      messages.push({ id: message.id, kept, dropped });
    }

    // Both edits hold their shared locks and wait for the author's row
    const held = holdUser(alice.id);
    await held.locked;
    const edits = [
      sealedEdit(alice, key, messages[0].id, [messages[0].kept]),
      sealedEdit(second, secondKey, messages[1].id, [messages[1].kept]),
    ];
    try {
      await waitBlocked(2);
    } finally {
      await held.release();
    }
    const results = await Promise.all(edits);
    expect(results.map((res) => res.status)).toEqual([200, 200]);
    for (const { dropped } of messages) {
      expect((await row(dropped))?.deletedAt).toBeInstanceOf(Date);
    }
  }, 60_000);

  it('gives a late edit that lists a dropped file the stored version', async () => {
    const key = await openChat();
    const [kept, dropped] = await twoFiles();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed, {
      attachments: [kept, dropped],
    }).expect(201);
    const winner = await sealedEdit(alice, key, message.id, [kept]);
    expect(winner.status).toBe(200);

    const late = await sealedEdit(alice, key, message.id, [kept, dropped]);

    refused(late, 409, ErrorCode.E2EE_REVISION_STALE);
    expect(late.body).toMatchObject({ revision: 1 });
  }, 60_000);

  it('changes nothing when the stored bytes are sent again with a shorter list', async () => {
    const key = await openChat();
    const [kept, dropped] = await twoFiles();
    const message = sealedMessage(key);
    await sendSealed(alice, message.sealed, {
      attachments: [kept, dropped],
    }).expect(201);

    await as(alice.session)
      .patch(`/api/messages/${message.id}`, {
        sealed: message.sealed,
        attachments: [],
      })
      .expect(200);

    expect(
      await db.messageAttachment.count({ where: { messageId: message.id } }),
    ).toBe(2);
    for (const fileId of [kept, dropped]) {
      expect((await row(fileId))?.deletedAt).toBeNull();
    }
  }, 60_000);

  it('uses an attached file only once, even when two posts race', async () => {
    const key = await openChat();
    const f1 = await uploaded(alice.session);
    const first = sealedMessage(key);
    const second = sealedMessage(key);
    const [a, b] = await Promise.all([
      sendSealed(alice, first.sealed, { attachments: [f1] }),
      sendSealed(alice, second.sealed, { attachments: [f1] }),
    ]);
    expect([a.status, b.status].sort()).toEqual([201, 403]);
    const loser = a.status === 403 ? a : b;
    refused(loser, 403, ErrorCode.FILE_NOT_OWNED);
    expect(await db.messageAttachment.count({ where: { fileId: f1 } })).toBe(1);
    expect((await row(f1))?.fileMessageId).toBe(
      a.status === 201 ? first.id : second.id,
    );
  }, 60_000);

  it('releases files no sealed post attached with the unused-upload job', async () => {
    const key = await openChat();
    const unused = await uploaded(alice.session, Buffer.alloc(111, 1));
    const attached = await uploaded(alice.session, Buffer.alloc(222, 1));
    await sendSealed(alice, sealedMessage(key).sealed, {
      attachments: [attached],
    }).expect(201);
    await db.file.update({
      where: { id: unused },
      data: { uploadedAt: new Date(Date.now() - 8 * 24 * 60 * 60 * 1000) },
    });

    await files.releaseUnusedUploads();

    expect((await row(unused))?.deletedAt).toBeInstanceOf(Date);
    expect((await row(attached))?.deletedAt).toBeNull();
    expect(await used()).toBe(222);
  }, 60_000);

  it('never stores a file sentence or its name in database columns, Redis or logs', async () => {
    const marker = `file-marker-${randomUUID().slice(0, 8)}`;
    const markerBytes = Buffer.from(marker, 'utf8');
    const contains = (bytes: Buffer) => bytes.indexOf(markerBytes) >= 0;
    const key = await openChat();

    const scanDb = async () => {
      const columns = await db.$queryRaw<
        { table_name: string; column_name: string }[]
      >`
        SELECT table_name, column_name
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND data_type IN ('text', 'character varying', 'character', 'bytea')
      `;
      const hits: string[] = [];
      for (const column of columns) {
        const rows = await db.$queryRawUnsafe<Record<string, unknown>[]>(
          `SELECT "${column.column_name}" AS value FROM "${column.table_name}" WHERE "${column.column_name}" IS NOT NULL`,
        );
        for (const row of rows) {
          const value = row.value;
          const bytes = Buffer.isBuffer(value)
            ? value
            : Buffer.from(String(value), 'utf8');
          if (contains(bytes)) {
            hits.push(`${column.table_name}.${column.column_name}`);
            break;
          }
        }
      }
      return hits;
    };
    const redis = app.get<Redis>(REDIS_CLIENT);
    const scanRedis = async () => {
      const hits: string[] = [];
      for (const key of await redis.keys('*')) {
        const values = [Buffer.from(key, 'utf8')];
        if ((await redis.type(key)) === 'string') {
          values.push(Buffer.from((await redis.get(key)) ?? '', 'utf8'));
        }
        if (values.some(contains)) hits.push(key);
      }
      return hits;
    };

    const fileId = await uploaded(
      alice.session,
      Buffer.from(`${marker} inside the encrypted file`, 'utf8'),
    );
    const message = sealedMessage(key, { text: marker });
    await sendSealed(alice, message.sealed, {
      attachments: [fileId],
    }).expect(201);

    expect(await scanDb()).toEqual([]);
    expect(await scanRedis()).toEqual([]);
    expect(contains(Buffer.from(logger.dump(), 'utf8'))).toBe(false);
  }, 60_000);
});
