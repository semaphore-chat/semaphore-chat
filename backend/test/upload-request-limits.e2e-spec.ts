import * as request from 'supertest';
import type { Server } from 'http';
import { AddressInfo, connect } from 'net';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';

// Long against the pauses below, so a busy machine does not trip the timer
const IDLE_MS = 2000;
const OTHER_MS = 2000;
const PAUSE_MS = 250;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Upload limits apply only to multipart uploads. */
describe('Request limits on the upload route (e2e)', () => {
  let app: E2eApp;
  let token: string;
  let port: number;

  beforeAll(async () => {
    app = await createE2eApp({
      bodyLimits: { idleMs: IDLE_MS, otherMs: OTHER_MS },
    });
    await resetDatabase(app);
    await seedInstanceInvite(app);
    const creds = { username: 'uploader', password: 'Password123!' };
    await registerUser(app, creds);
    token = (await loginUser(app, creds.username, creds.password)).accessToken;
    await app.listen(0);
    const server = app.getHttpServer() as unknown as Server;
    port = (server.address() as AddressInfo).port;
  });

  afterAll(async () => {
    await app.close();
  });

  /**
   * Sends `body` in pieces over about 1.5x the ordinary limit, never idle.
   * Returns what the server answered, and whether it cut the connection
   * before the whole body was sent.
   */
  async function trickle(
    contentType: string | undefined,
    body: string,
    authorization: string | undefined = `Bearer ${token}`,
  ): Promise<{ received: string; cut: boolean }> {
    const client = connect(port);
    let received = '';
    let ended = false;
    let answer!: () => void;
    const answered = new Promise<void>((resolve) => (answer = resolve));
    client.on('data', (chunk) => {
      received += chunk.toString();
      answer();
    });
    client.on('close', () => {
      ended = true;
      answer();
    });
    client.on('error', () => {});
    client.write(
      [
        'POST /api/file-upload HTTP/1.1',
        'Host: x',
        ...(authorization ? [`Authorization: ${authorization}`] : []),
        ...(contentType ? [`Content-Type: ${contentType}`] : []),
        `Content-Length: ${body.length}`,
        '',
        '',
      ].join('\r\n'),
    );
    const pieces = Math.ceil((OTHER_MS * 1.5) / PAUSE_MS);
    const size = Math.ceil(body.length / pieces);
    let sent = 0;
    for (; sent < body.length && !ended; sent += size) {
      client.write(body.slice(sent, sent + size));
      await wait(PAUSE_MS);
    }
    const cut = ended;
    if (!cut) await answered;
    client.destroy();
    return { received, cut };
  }

  const form = [
    '--XX',
    'Content-Disposition: form-data; name="resourceType"',
    '',
    'MESSAGE_ATTACHMENT',
    '--XX',
    'Content-Disposition: form-data; name="file"; filename="a.txt"',
    'Content-Type: text/plain',
    '',
    'a'.repeat(200),
    '--XX--',
    '',
  ].join('\r\n');

  it.each([
    'multipart/form-data; boundary=XX',
    'Multipart/Form-Data; boundary=XX',
    'multipart/form-data; charset=utf-8; boundary="XX"',
  ])('gives %s the upload time limit', async (contentType) => {
    const { received, cut } = await trickle(contentType, form);
    expect(cut).toBe(false);
    expect(received).toMatch(/^HTTP\/1\.1 201 /);
  });

  it.each([
    undefined,
    'application/octet-stream',
    'text/plain',
    'application/json',
    'application/x-www-form-urlencoded',
    'multipart/mixed; boundary=XX',
    'text/plain; x=multipart/form-data',
    'multipart/form-data-not; boundary=XX',
  ])('gives %s the ordinary time limit', async (contentType) => {
    expect((await trickle(contentType, form)).cut).toBe(true);
  });

  it('applies the ordinary time limit after an early answer', async () => {
    const { received, cut } = await trickle('text/plain', form, '');
    expect(received).toMatch(/^HTTP\/1\.1 401 /);
    expect(cut).toBe(true);
  });

  it.each([
    ['application/json', JSON.stringify({ a: 'a'.repeat(200_000) })],
    ['application/x-www-form-urlencoded', `a=${'a'.repeat(200_000)}`],
  ])('gives %s the ordinary size limit', async (contentType, body) => {
    await request(app.getHttpServer())
      .post('/api/file-upload')
      .set('Authorization', `Bearer ${token}`)
      .set('Content-Type', contentType)
      .send(body)
      .expect(413);
  });
});
