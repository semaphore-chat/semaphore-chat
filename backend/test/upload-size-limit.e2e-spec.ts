import { mkdtemp, readdir, rm } from 'fs/promises';
import { request as httpRequest, IncomingMessage, Server } from 'http';
import type { AddressInfo } from 'net';
import { tmpdir } from 'os';
import { join } from 'path';
import * as request from 'supertest';
import { DatabaseService } from '@/database/database.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';

/**
 * The instance's "Max file size" is the one limit for message attachments of
 * every type. Lowered here: real uploads of hundreds of MB are too
 * heavy.
 */
describe('Instance upload size limit (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let token: string;

  const LIMIT = 51 * 1024 * 1024;
  const MB = 1024 * 1024;
  let uploadDir: string;
  let previousDest: string | undefined;

  /** `size` bytes starting with what the type's content check looks for. */
  const content = (header: number[], size: number) => {
    const buffer = Buffer.alloc(size, 0x61);
    Buffer.from(header).copy(buffer);
    return buffer;
  };

  const types: Array<[string, string, number[]]> = [
    ['image/jpeg', 'a.jpg', [0xff, 0xd8, 0xff, 0xe0]],
    ['video/webm', 'a.webm', [0x1a, 0x45, 0xdf, 0xa3]],
    ['audio/ogg', 'a.ogg', [0x4f, 0x67, 0x67, 0x53]],
    ['text/plain', 'a.txt', []],
  ];

  const upload = (
    mimetype: string,
    filename: string,
    body: Buffer,
    resourceType = 'MESSAGE_ATTACHMENT',
  ) =>
    request(app.getHttpServer())
      .post('/api/file-upload')
      .set('Authorization', `Bearer ${token}`)
      .field('resourceType', resourceType)
      .attach('file', body, { filename, contentType: mimetype });

  const tooLarge = expect.objectContaining({
    statusCode: 413,
    errorCode: 'STORAGE_QUOTA_EXCEEDED',
    message: 'File exceeds maximum size of 51.0 MB',
  }) as unknown;

  const setLimit = (maxFileSizeBytes: number) =>
    db.instanceSettings.updateMany({ data: { maxFileSizeBytes } });

  const stored = async () => (await readdir(uploadDir)).sort();

  beforeAll(async () => {
    previousDest = process.env.FILE_UPLOAD_DEST;
    uploadDir = await mkdtemp(join(tmpdir(), 'upload-size-'));
    process.env.FILE_UPLOAD_DEST = uploadDir;
    app = await createE2eApp();
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    const creds = { username: 'sizer', password: 'Password123!' };
    await registerUser(app, creds);
    token = (await loginUser(app, creds.username, creds.password)).accessToken;
    // Creates the settings row
    await request(app.getHttpServer()).get('/api/instance/settings/public');
    await setLimit(LIMIT);
  });

  afterAll(async () => {
    await app.close();
    if (previousDest === undefined) delete process.env.FILE_UPLOAD_DEST;
    else process.env.FILE_UPLOAD_DEST = previousDest;
    await rm(uploadDir, { recursive: true, force: true });
  });

  it.each(types)(
    'takes %s at the limit and refuses one byte more',
    async (mimetype, filename, header) => {
      await upload(mimetype, filename, content(header, LIMIT)).expect(201);
      const before = await stored();
      const refused = await upload(
        mimetype,
        filename,
        content(header, LIMIT + 1),
      ).expect(413);
      expect(refused.body).toEqual(tooLarge);
      expect(await stored()).toEqual(before);
    },
    60_000,
  );

  it('shows an image too large for a thumbnail as a file', async () => {
    const stored = await upload(
      'image/jpeg',
      'big.jpg',
      content([0xff, 0xd8, 0xff, 0xe0], LIMIT),
    ).expect(201);
    expect(stored.body).toMatchObject({
      filename: 'big.jpg',
      mimeType: 'application/octet-stream',
      fileType: 'OTHER',
    });
  }, 60_000);

  it('refuses an upload over the limit before storing any of it', async () => {
    const server = app.getHttpServer() as Server;
    if (!server.listening) await new Promise<void>((r) => server.listen(0, r));
    const before = await stored();
    const head = Buffer.from(
      '--b\r\nContent-Disposition: form-data; name="resourceType"\r\n\r\n' +
        'MESSAGE_ATTACHMENT\r\n--b\r\nContent-Disposition: form-data; ' +
        'name="file"; filename="a.txt"\r\nContent-Type: text/plain\r\n\r\n',
    );
    const tail = Buffer.from('\r\n--b--\r\n');
    const body = Buffer.alloc(LIMIT + MB, 0x61);
    const req = httpRequest({
      port: (server.address() as AddressInfo).port,
      method: 'POST',
      path: '/api/file-upload',
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'multipart/form-data; boundary=b',
        'Content-Length': head.length + body.length + tail.length,
        Connection: 'close',
      },
    });
    const answer = new Promise<IncomingMessage>((resolve, reject) => {
      req.on('response', resolve);
      req.on('error', reject);
    });

    req.write(head);
    await new Promise((r) => req.write(body.subarray(0, 2 * MB), r));
    // Long enough for an upload parser to have opened its file
    await new Promise((r) => setTimeout(r, 500));
    expect(await stored()).toEqual(before);
    req.write(body.subarray(2 * MB));
    req.end(tail);

    const res = await answer;
    let text = '';
    for await (const chunk of res) text += chunk;
    expect(res.statusCode).toBe(413);
    expect(JSON.parse(text)).toEqual(tooLarge);
    expect(await stored()).toEqual(before);
  }, 60_000);

  it('refuses an upload once the quota is used up', async () => {
    const { storageQuotaBytes, storageUsedBytes } =
      await db.user.findFirstOrThrow();
    await db.user.updateMany({
      data: { storageQuotaBytes: 0, storageUsedBytes: 0 },
    });
    const before = await stored();
    // Over the multipart allowance, then within it
    for (const size of [MB, 10]) {
      const refused = await upload(
        'text/plain',
        'a.txt',
        content([], size),
      ).expect(413);
      expect(refused.body).toMatchObject({
        statusCode: 413,
        errorCode: 'STORAGE_QUOTA_EXCEEDED',
        message: 'Upload would exceed storage quota. 0.0 B remaining',
      });
    }
    expect(await stored()).toEqual(before);
    await db.user.updateMany({
      data: { storageQuotaBytes, storageUsedBytes },
    });
  });

  it('follows an admin who lowers the limit', async () => {
    await setLimit(1024 * 1024);
    await upload('text/plain', 'a.txt', content([], 1024 * 1024 + 1)).expect(
      413,
    );
    await upload('text/plain', 'a.txt', content([], 1024 * 1024)).expect(201);
    await setLimit(LIMIT);
  });

  it('keeps the smaller limit of a profile picture', async () => {
    await upload(
      'image/jpeg',
      'me.jpg',
      content([0xff, 0xd8, 0xff, 0xe0], 11 * 1024 * 1024),
      'USER_AVATAR',
    ).expect(422);
  });
});
