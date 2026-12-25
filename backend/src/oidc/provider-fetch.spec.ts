import { createServer, Server } from 'http';
import { createServer as createTcpServer, AddressInfo } from 'net';
import { networkInterfaces } from 'os';
import { createProviderFetch } from './provider-fetch';

/** T8: what the server may be made to call on the provider's behalf. */
describe('createProviderFetch', () => {
  let server: Server;
  let base: string;
  let port: number;
  let paths: string[];

  const strict = createProviderFetch({ allowInsecure: false });
  const insecure = createProviderFetch({
    allowInsecure: true,
    timeoutMs: 500,
    maxBytes: 1000,
  });

  beforeAll(async () => {
    server = createServer((req, res) => {
      paths.push(req.url ?? '');
      if (req.url === '/redirect') {
        res.writeHead(302, { location: '/target' }).end();
      } else if (req.url === '/big') {
        res.end('x'.repeat(1001));
      } else if (req.url === '/slow') {
        res.writeHead(200);
        res.write('a');
      } else {
        res.writeHead(200, { 'content-type': 'application/json' });
        res.end('{"ok":true}');
      }
    });
    await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
    port = (server.address() as AddressInfo).port;
    base = `http://127.0.0.1:${port}`;
  });

  afterAll(() => {
    server.closeAllConnections();
    server.close();
  });

  beforeEach(() => {
    paths = [];
  });

  it('reads an answer', async () => {
    const response = await insecure(`${base}/ok`);

    expect(response).toBeInstanceOf(Response);
    await expect(response.json()).resolves.toEqual({ ok: true });
  });

  it('refuses http unless the operator allows it', async () => {
    await expect(strict(`${base}/ok`)).rejects.toThrow('over https');
    expect(paths).toEqual([]);
  });

  it.each([
    'https://127.0.0.1/',
    'https://127.8.9.10/',
    'https://[::1]/',
    'https://0.0.0.0/',
    'https://169.254.169.254/latest/meta-data',
    'https://[::ffff:127.0.0.1]/',
    'https://[fe80::1]/',
  ])('refuses the address %s', async (url) => {
    await expect(strict(url)).rejects.toThrow('Refusing to connect');
  });

  it.each([
    'http://169.254.169.254/latest/meta-data',
    'http://[fd00:ec2::254]/',
    'http://100.100.100.200/',
    'http://[::ffff:169.254.169.254]/',
  ])('refuses %s even when insecure providers are allowed', async (url) => {
    await expect(insecure(url)).rejects.toThrow('Refusing to connect');
  });

  it('refuses a name that resolves to loopback, when connecting', async () => {
    const error = await strict(`https://localhost:${port}/ok`).catch(
      (e: Error) => e,
    );

    expect((error as Error & { cause: Error }).cause.message).toContain(
      'non-public address',
    );
    expect(paths).toEqual([]);
  });

  it('reaches a provider on a private network', async () => {
    const own = Object.values(networkInterfaces())
      .flat()
      .find((i) => i && !i.internal && i.family === 'IPv4')!.address;
    expect(own).toMatch(/^(10|172|192\.168)\./);
    let connections = 0;
    const tcp = createTcpServer((socket) => {
      connections++;
      socket.destroy();
    });
    await new Promise<void>((done) => tcp.listen(0, own, done));

    await expect(
      strict(`https://${own}:${(tcp.address() as AddressInfo).port}/`),
    ).rejects.toThrow();

    expect(connections).toBe(1);
    tcp.close();
  });

  it('does not follow a redirect', async () => {
    await expect(insecure(`${base}/redirect`)).rejects.toThrow('redirect');
    expect(paths).toEqual(['/redirect']);
  });

  it('stops reading a large answer', async () => {
    await expect(insecure(`${base}/big`)).rejects.toThrow('too much data');
  });

  it('gives up on an answer that does not finish', async () => {
    await expect(insecure(`${base}/slow`)).rejects.toThrow(/timeout/i);
  });
});
