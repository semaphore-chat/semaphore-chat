import * as fs from 'fs';
import * as http from 'http';
import * as os from 'os';
import * as path from 'path';
import { AddressInfo } from 'net';
import { Writable } from 'stream';
import * as request from 'supertest';
import { StorageQuotaService } from '@/storage-quota/storage-quota.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';

/**
 * Whenever an upload ends without a stored file, the temporary file it wrote
 * is removed. Counted in a real upload folder.
 */
describe('Upload leftovers (e2e)', () => {
  let app: E2eApp;
  let token: string;
  let uploadDir: string;
  let previousDest: string | undefined;

  /** A 1×1 PNG. */
  const TINY_PNG = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    'base64',
  );

  const files = () => fs.readdirSync(uploadDir).length;

  const upload = (
    fields: Record<string, string> = { resourceType: 'MESSAGE_ATTACHMENT' },
    contentType = 'image/png',
    content: Buffer = TINY_PNG,
  ) => {
    let req = request(app.getHttpServer())
      .post('/api/file-upload')
      .set('Authorization', `Bearer ${token}`);
    for (const [name, value] of Object.entries(fields)) {
      req = req.field(name, value);
    }
    return req.attach('file', content, { filename: 'a.png', contentType });
  };

  async function until(condition: () => boolean): Promise<void> {
    for (let i = 0; i < 500 && !condition(); i++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    expect(condition()).toBe(true);
  }

  beforeAll(async () => {
    previousDest = process.env.FILE_UPLOAD_DEST;
    uploadDir = fs.mkdtempSync(path.join(os.tmpdir(), 'upload-leftovers-'));
    process.env.FILE_UPLOAD_DEST = uploadDir;
    app = await createE2eApp();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    const creds = { username: 'it-leftovers', password: 'Password123!' };
    await registerUser(app, creds);
    token = (await loginUser(app, creds.username, creds.password)).accessToken;
  });

  afterEach(() => {
    jest.restoreAllMocks();
    for (const name of fs.readdirSync(uploadDir)) {
      fs.rmSync(path.join(uploadDir, name));
    }
  });

  afterAll(async () => {
    await app.close();
    fs.rmSync(uploadDir, { recursive: true, force: true });
    if (previousDest === undefined) delete process.env.FILE_UPLOAD_DEST;
    else process.env.FILE_UPLOAD_DEST = previousDest;
  });

  it('keeps the file of a successful upload', async () => {
    await upload().expect(201);
    expect(files()).toBe(1);
  });

  it('removes a file of a refused type', async () => {
    await upload(undefined, 'font/ttf').expect(422);
    expect(files()).toBe(0);
  });

  it('removes a file over its size cap', async () => {
    await upload(
      undefined,
      'image/png',
      Buffer.alloc(25 * 1024 * 1024 + 1),
    ).expect(422);
    expect(files()).toBe(0);
  });

  it.each<[string, Record<string, string>]>([
    ['an unknown resourceType', { resourceType: 'NOPE' }],
    ['no resourceType', {}],
  ])('removes the file of a body with %s', async (_name, fields) => {
    await upload(fields).expect(400);
    expect(files()).toBe(0);
  });

  it('removes the file of an upload for a target the user may not use', async () => {
    await upload({
      resourceType: 'USER_AVATAR',
      resourceId: 'someone-else',
    }).expect(403);
    expect(files()).toBe(0);
  });

  it.each(['canUploadFile', 'reserveStorage'] as const)(
    'removes the file when %s fails inside the service',
    async (method) => {
      jest
        .spyOn(app.get(StorageQuotaService, { strict: false }), method)
        .mockRejectedValue(new Error('boom'));
      await upload().expect(500);
      expect(files()).toBe(0);
    },
  );

  it('removes the partial file when writing it fails', async () => {
    jest.spyOn(fs, 'createWriteStream').mockImplementationOnce((file) => {
      fs.writeFileSync(file, 'partial');
      return new Writable({
        write: (_chunk, _encoding, done) => done(new Error('disk error')),
      }) as fs.WriteStream;
    });
    await upload().expect(500);
    await until(() => files() === 0);
  });

  it('removes the partial file when the client disconnects', async () => {
    const server = app.getHttpServer() as unknown as http.Server;
    if (!server.listening) {
      await new Promise<void>((resolve) => server.listen(0, resolve));
    }
    const req = http.request({
      port: (server.address() as AddressInfo).port,
      method: 'POST',
      path: '/api/file-upload',
      headers: {
        Authorization: `Bearer ${token}`,
        'Content-Type': 'multipart/form-data; boundary=x',
        'Content-Length': 10 * 1024 * 1024,
      },
    });
    req.on('error', () => {});
    req.write(
      '--x\r\nContent-Disposition: form-data; name="file"; filename="a.png"\r\n' +
        'Content-Type: image/png\r\n\r\n',
    );
    req.write(Buffer.alloc(1024 * 1024));
    await until(() => files() === 1);
    req.destroy();
    await until(() => files() === 0);
  });
});
