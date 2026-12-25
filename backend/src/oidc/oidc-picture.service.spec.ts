import { ConfigService } from '@nestjs/config';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { User } from '@prisma/client';
import { mkdtemp, readdir, rm } from 'fs/promises';
import { createServer, Server } from 'http';
import type { AddressInfo } from 'net';
import { tmpdir } from 'os';
import { join } from 'path';
import { DatabaseService } from '@/database/database.service';
import { FileUploadService } from '@/file-upload/file-upload.service';
import { OidcPictureService, PICTURE_MAX_BYTES } from './oidc-picture.service';

const PNG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0]);
const user = { id: 'u1', username: 'u1' } as User;

/** T9, and what is left behind. A local server stands for the provider. */
describe('OidcPictureService', () => {
  let server: Server;
  let origin: string;
  let folder: string;
  let requests: string[];
  let upload: jest.Mock;
  let remove: jest.Mock;
  let updateMany: jest.Mock;

  const service = (insecure = true) =>
    new OidcPictureService(
      {
        user: {
          updateMany,
          findUniqueOrThrow: jest.fn().mockResolvedValue({}),
        },
      } as unknown as DatabaseService,
      { uploadFile: upload, remove } as unknown as FileUploadService,
      new ConfigService({
        OIDC_ALLOW_INSECURE_HTTP: String(insecure),
        FILE_UPLOAD_DEST: folder,
      }),
      new EventEmitter2(),
    );
  const adopt = (path: string, insecure = true, issuer = origin) =>
    service(insecure).adopt(user, new URL(path, origin).href, issuer);

  beforeAll(async () => {
    server = createServer((req, res) => {
      requests.push(req.url!);
      if (req.url === '/redirect') {
        res.writeHead(302, { location: '/png' });
        return res.end();
      }
      if (req.url === '/missing') {
        res.writeHead(404);
        return res.end(PNG);
      }
      res.writeHead(200, { 'content-type': 'image/png' });
      if (req.url === '/text') return res.end('not an image');
      if (req.url === '/huge') {
        return res.end(Buffer.concat([PNG, Buffer.alloc(PICTURE_MAX_BYTES)]));
      }
      res.end(PNG);
    });
    await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
    origin = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  });

  afterAll(async () => {
    server.closeAllConnections();
    await new Promise((done) => server.close(done));
  });

  beforeEach(async () => {
    requests = [];
    folder = await mkdtemp(join(tmpdir(), 'oidc-picture-'));
    upload = jest.fn().mockResolvedValue({ id: 'file-1' });
    remove = jest.fn();
    updateMany = jest.fn().mockResolvedValue({ count: 1 });
  });

  afterEach(() => rm(folder, { recursive: true, force: true }));

  it('uploads it as an avatar, only where there is none', async () => {
    await adopt('/png');
    expect(upload).toHaveBeenCalledWith(
      expect.objectContaining({ mimetype: 'image/png', size: PNG.length }),
      { resourceType: 'USER_AVATAR', resourceId: 'u1' },
      expect.objectContaining({ id: 'u1' }),
    );
    expect(updateMany).toHaveBeenCalledWith({
      where: { id: 'u1', avatarUrl: null },
      data: { avatarUrl: 'file-1' },
    });
    expect(remove).not.toHaveBeenCalled();
  });

  it('releases the upload when the person has chosen one meanwhile', async () => {
    updateMany.mockResolvedValue({ count: 0 });
    await adopt('/png');
    expect(remove).toHaveBeenCalledWith('file-1', 'u1');
  });

  it('leaves no file behind when the upload fails', async () => {
    upload.mockRejectedValue(new Error('quota'));
    await expect(adopt('/png')).resolves.toBeUndefined();
    await expect(readdir(folder)).resolves.toEqual([]);
  });

  it.each(['/redirect', '/missing', '/text', '/huge'])(
    'takes nothing from %s',
    async (path) => {
      await adopt(path);
      expect(upload).not.toHaveBeenCalled();
      await expect(readdir(folder)).resolves.toEqual([]);
    },
  );

  it('needs https and a public address unless insecure is allowed', async () => {
    await adopt('/png', false);
    expect(requests).toEqual([]);
  });

  it("allows loopback and http for the provider's own address only", async () => {
    // Insecure is allowed, but this server is not the provider
    await adopt('/png', true, 'https://id.example.test');
    expect(requests).toEqual([]);
    expect(upload).not.toHaveBeenCalled();
  });

  it('reaches a private address only on the host and port of the provider', async () => {
    const warn = jest.fn();
    const picture = service(false);
    (picture as unknown as { logger: { warn: jest.Mock } }).logger.warn = warn;
    await picture.adopt(
      user,
      'https://10.0.0.1:8443/a.png',
      'https://10.0.0.1',
    );
    expect(warn.mock.calls[0][0]).toMatch(/Refusing to connect/);
  });

  it.each([
    'https://10.0.0.1/a.png',
    'https://192.168.1.1/a.png',
    'https://169.254.169.254/latest',
    'https://[fd00::1]/a.png',
    'file:///etc/passwd',
    'data:image/png;base64,iVBORw0KGgo=',
    'not an address',
  ])('refuses %s without connecting', async (address) => {
    const warn = jest.fn();
    const picture = service(false);
    (picture as unknown as { logger: { warn: jest.Mock } }).logger.warn = warn;
    await picture.adopt(user, address, 'https://id.example.test');
    expect(upload).not.toHaveBeenCalled();
    expect(warn).toHaveBeenCalledTimes(1);
    expect(warn.mock.calls[0][0]).toMatch(
      /Refusing to connect|over https|Not an address/,
    );
    expect(warn.mock.calls[0][0]).not.toContain('a.png');
  });
});
