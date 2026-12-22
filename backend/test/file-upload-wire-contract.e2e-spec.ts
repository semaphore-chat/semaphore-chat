import { mkdirSync, writeFileSync } from 'fs';
import { dirname, resolve } from 'path';
import * as request from 'supertest';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { schemaErrors } from './helpers/wire-schema';

/**
 * Real upload and delete replies, validated against backend/openapi.json with
 * every object closed. Generated clients decode these against the spec, so a
 * required field the server never sends breaks every upload.
 *
 * Set RECORD_WIRE_PAYLOADS to write the replies to
 * test/fixtures/file-upload-replies.json: the native client decodes a copy of
 * it (native/crates/semaphore-wire/tests/data/upload-replies.json).
 */
describe('File upload wire contract (e2e)', () => {
  let app: E2eApp;
  let token: string;
  let userId: string;
  let messageId: string;
  const recorded: Record<string, unknown> = {};

  const http = () => request(app.getHttpServer());
  const auth = () => `Bearer ${token}`;

  const TINY_PNG = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    'base64',
  );

  beforeAll(async () => {
    app = await createE2eApp();
    await resetDatabase(app);
    await seedInstanceInvite(app);
    const creds = { username: 'fu-wire', password: 'Password123!' };
    userId = (await registerUser(app, creds)).id;
    token = (await loginUser(app, creds.username, creds.password)).accessToken;
    const community = await http()
      .post('/api/community')
      .set('Authorization', auth())
      .send({ name: 'Uploads', description: 'e2e' })
      .expect(201);
    const channel = await http()
      .post('/api/channels')
      .set('Authorization', auth())
      .send({
        name: 'files',
        communityId: (community.body as { id: string }).id,
        type: 'TEXT',
        isPrivate: false,
      })
      .expect(201);
    const message = await http()
      .post('/api/messages')
      .set('Authorization', auth())
      .send({
        channelId: (channel.body as { id: string }).id,
        spans: [
          {
            type: 'PLAINTEXT',
            text: 'file',
            userId: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
        attachments: [],
      })
      .expect(201);
    messageId = (message.body as { id: string }).id;
  });

  afterAll(async () => {
    if (process.env.RECORD_WIRE_PAYLOADS) {
      const file = resolve(__dirname, 'fixtures/file-upload-replies.json');
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, `${JSON.stringify(recorded, null, 2)}\n`);
    }
    await app.close();
  });

  it.each([
    ['messageImage', 'MESSAGE_ATTACHMENT', 'a.png', 'image/png', TINY_PNG],
    ['avatar', 'USER_AVATAR', 'me.png', 'image/png', TINY_PNG],
    [
      'textFile',
      'MESSAGE_ATTACHMENT',
      'notes.txt',
      'text/plain',
      Buffer.from('notes'),
    ],
  ])(
    'the upload and delete replies for %s match the spec',
    async (name, resourceType, filename, contentType, bytes) => {
      const uploaded = await http()
        .post('/api/file-upload')
        .set('Authorization', auth())
        .field('resourceType', resourceType)
        .field(
          'resourceId',
          resourceType === 'USER_AVATAR' ? userId : messageId,
        )
        .attach('file', bytes, { filename, contentType })
        .expect(201);
      recorded[name] = uploaded.body;
      expect(schemaErrors('FileUploadResponseDto', uploaded.body)).toEqual([]);

      const deleted = await http()
        .delete(`/api/file-upload/${(uploaded.body as { id: string }).id}`)
        .set('Authorization', auth())
        .expect(200);
      expect(schemaErrors('FileUploadResponseDto', deleted.body)).toEqual([]);
    },
  );
});
