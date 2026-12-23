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
    // Answers without reading the body
    app.post('/refuse', (_req, res) => {
      res.status(401).send('refused');
    });
    app.all('/now', (_req, res) => {
      res.send('now');
    });
    // Reads the whole body, then answers slowly
    app.post('/slow', express.text(), (_req, res) => {
      setTimeout(() => res.send('slow'), OTHER_BODY_MS * 1.5);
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

  const send = (path: string, length: number, body: string, type?: string) =>
    client.write(
      `POST ${path} HTTP/1.1\r\nHost: x\r\n` +
        (type ? `Content-Type: ${type}\r\n` : '') +
        `Content-Length: ${length}\r\n\r\n${body}`,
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
  const trickle = async (path: string, type?: string) => {
    const bytes = 11;
    send(path, bytes, 'a', type);
    let sent = 1;
    for (; sent < bytes && !client.destroyed; sent++) {
      await wait(IDLE_MS / 4);
      client.write('a');
    }
    return sent;
  };

  it('drops a body that trickles in for too long', async () => {
    await Promise.all([trickle('/read'), closed, aborted]);
    expect(received).toBe('');
  }, 20_000);

  it('drops a body still arriving after its request was answered', async () => {
    const sent = await trickle('/refuse');
    await closed;
    expect(received).toContain('refused');
    // Cut off by the server before the body was all sent
    expect(sent).toBeLessThan(11);
  }, 20_000);

  describe('its timer', () => {
    type Timer = ReturnType<typeof setTimeout> & { _destroyed: boolean };
    let spy: jest.SpyInstance;

    beforeEach(() => (spy = jest.spyOn(global, 'setTimeout')));
    afterEach(() => spy.mockRestore());

    /** The body timers started, and how many are still pending. */
    const timers = () => {
      const started = spy.mock.calls.flatMap((call, i) =>
        call[1] === OTHER_BODY_MS ? [spy.mock.results[i].value as Timer] : [],
      );
      return {
        started: started.length,
        pending: started.filter((timer) => !timer._destroyed).length,
      };
    };

    /** Waits for the request to reach the server, which can take a while on a busy machine. */
    const timerStarted = async () => {
      for (let i = 0; i < 400 && timers().started === 0; i++) await wait(10);
      expect(timers().started).toBe(1);
    };

    /** Waits, for well under the limit, for no timer to be pending. */
    const noneLeft = async () => {
      for (let i = 0; i < 50 && timers().pending > 0; i++) await wait(10);
      expect(timers()).toEqual({ started: 1, pending: 0 });
    };

    it('is gone after a request without a body', async () => {
      client.write('GET /now HTTP/1.1\r\nHost: x\r\n\r\n');
      await answer('now');
      await noneLeft();
    });

    it('is gone once the body has arrived, before a slow answer', async () => {
      send('/slow', 3, 'abc', 'text/plain');
      await timerStarted();
      await noneLeft();
      expect(received).toBe('');
    });

    it('is gone after an early answer to a whole body', async () => {
      send('/refuse', 3, 'abc');
      await answer('refused');
      await noneLeft();
    });

    it('is gone once the rest of the body follows an early answer', async () => {
      send('/refuse', 6, 'abc');
      await answer('refused');
      expect(timers().pending).toBe(1);
      client.write('def');
      await noneLeft();
    });

    it('is gone when the connection ends before the body and the answer', async () => {
      send('/read', 10, 'abc');
      await timerStarted();
      client.destroy();
      await noneLeft();
    });

    it('is gone when the connection ends after an early answer', async () => {
      send('/refuse', 10, 'abc');
      await answer('refused');
      client.destroy();
      await noneLeft();
    });
  });

  it.each([
    ['a whole body', 3, 'abc', ''],
    ['the rest of a body', 6, 'abc', 'def'],
  ])(
    'keeps the connection for a later slow answer after %s',
    async (_, length, body, rest) => {
      send('/refuse', length, body);
      await answer('refused');
      client.write(rest);
      await wait(IDLE_MS / 10);
      client.write(
        'POST /slow HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n',
      );
      await answer('slow');
    },
    20_000,
  );

  it('gives a multipart upload longer', async () => {
    const got = answer('got 11');
    await trickle(UPLOAD_PATH, 'multipart/form-data; boundary=x');
    await got;
  }, 20_000);

  it('gives another body on the upload route no longer', async () => {
    await Promise.all([
      trickle(UPLOAD_PATH, 'application/octet-stream'),
      closed,
      aborted,
    ]);
    expect(received).toBe('');
  }, 20_000);
});
