import * as express from 'express';
import { createServer, Server } from 'http';
import { AddressInfo, connect, Socket } from 'net';
import {
  dropStalledRequestBodies,
  limitOtherBodies,
  UPLOAD_PATH,
} from './request-limits';

// Long against the pauses below, so a busy machine does not trip the timer
const IDLE_MS = 1000;
const OTHER_BODY_MS = IDLE_MS * 2;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

describe('dropStalledRequestBodies', () => {
  let server: Server;
  let client: Socket;
  let received: string;
  let closed: Promise<void>;
  let aborted: Promise<void>;
  let onAborted: () => void;

  beforeEach(async () => {
    aborted = new Promise((resolve) => (onAborted = resolve));
    received = '';
    const app = express();
    app.use(dropStalledRequestBodies(IDLE_MS));
    app.use(limitOtherBodies(OTHER_BODY_MS));
    // Reads the body late, as a route does after its guards
    app.post(['/read', UPLOAD_PATH], (req, res) => {
      req.on('aborted', onAborted);
      setTimeout(() => {
        let bytes = 0;
        req.on('data', (chunk: Buffer) => (bytes += chunk.length));
        req.on('end', () => {
          setTimeout(() => res.send(`got ${bytes}`), IDLE_MS * 1.5);
        });
      }, IDLE_MS / 10);
    });
    // Never reads the body, and answers slowly
    app.post('/ignore', (_req, res) => {
      setTimeout(() => res.send('ignored'), IDLE_MS * 1.5);
    });
    server = createServer(app);
    await new Promise<void>((resolve) => server.listen(0, resolve));
    client = connect((server.address() as AddressInfo).port);
    client.on('data', (chunk) => (received += chunk.toString()));
    client.on('error', () => {});
    closed = new Promise((resolve) => client.on('close', () => resolve()));
  });

  afterEach(async () => {
    client.destroy();
    server.closeAllConnections();
    await new Promise((resolve) => server.close(resolve));
  });

  const send = (path: string, length: number, body: string) =>
    client.write(
      `POST ${path} HTTP/1.1\r\nHost: x\r\nContent-Length: ${length}\r\n\r\n${body}`,
    );

  /** Waits for `text` in the answer, or for the connection to end without it. */
  const answer = (text: string) =>
    Promise.race([
      closed,
      new Promise<void>((resolve) => {
        client.on('data', () => received.includes(text) && resolve());
      }),
    ]).then(() => expect(received).toContain(text));

  it('drops a connection whose body stops arriving', async () => {
    send('/read', 10, 'abc');
    await Promise.all([closed, aborted]);
    expect(received).toBe('');
  });

  it('lets a slow body that keeps arriving through, and a slow answer after it', async () => {
    send('/read', 6, 'a');
    const got = answer('got 6');
    for (const byte of 'bcdef') {
      await wait(IDLE_MS / 4);
      client.write(byte);
    }
    await got;
  });

  it('does not cut the answer when the handler never reads the body', async () => {
    // Node starts the answer's idle clock only while the body is incomplete
    send('/ignore', 4, 'abc');
    const got = answer('ignored');
    await wait(IDLE_MS / 10);
    client.write('d');
    await got;
  });

  /** Sends a byte every quarter of the idle limit, past OTHER_BODY_MS. */
  const trickle = async (path: string) => {
    const bytes = 11;
    send(path, bytes, 'a');
    for (let sent = 1; sent < bytes && !client.destroyed; sent++) {
      await wait(IDLE_MS / 4);
      client.write('a');
    }
  };

  it('drops a body that trickles in for too long', async () => {
    await Promise.all([trickle('/read'), closed, aborted]);
    expect(received).toBe('');
  }, 20_000);

  it('gives an upload longer', async () => {
    const got = answer('got 11');
    await trickle(UPLOAD_PATH);
    await got;
  }, 20_000);
});
