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

  // Over the old 25 MB image cap, so the images prove it is gone
  const LIMIT = 26 * 1024 * 1024;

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

  const setLimit = (maxFileSizeBytes: number) =>
    db.instanceSettings.updateMany({ data: { maxFileSizeBytes } });

  beforeAll(async () => {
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
  });

  it.each(types)(
    'takes %s at the limit and refuses one byte more',
    async (mimetype, filename, header) => {
      await upload(mimetype, filename, content(header, LIMIT)).expect(201);
      await upload(mimetype, filename, content(header, LIMIT + 1)).expect(413);
    },
    60_000,
  );

  it('follows an admin who lowers the limit', async () => {
    await setLimit(1024 * 1024);
    await upload(
      'text/plain',
      'a.txt',
      content([], 1024 * 1024 + 1),
    ).expect(413);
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
