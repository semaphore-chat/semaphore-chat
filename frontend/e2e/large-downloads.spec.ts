/**
 * Large downloads in a real browser, against the real backend: a 50 MB file arrives whole through the browser's own
 * download, a refusal never takes the page away, a `Range` with `If-Range` continues with the right bytes, and a cut
 * connection leaves no wrong bytes. Also run on Firefox and WebKit (the `large-downloads-*` projects).
 *
 * Playwright cannot press a browser's Pause or Resume: what Resume sends (`Range` + `If-Range`) is what is checked.
 */
import { createHash, randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import type { APIRequestContext, Page } from '@playwright/test';
import {
  test,
  expect,
  TEST_USER,
  API_BASE,
  loginViaApi,
  generateTestName,
  createTestCommunity,
  createTestChannel,
  deleteCommunity,
  sendTestMessage,
} from './fixtures';

const SIZE = 50 * 1024 * 1024;
/** Where the proxy cuts the connection. */
const CUT = 10 * 1024 * 1024;
const BYTES = randomBytes(SIZE);
const sha = (bytes: Buffer) => createHash('sha256').update(bytes).digest('hex');

test.use({ storageState: { cookies: [], origins: [] } });
test.describe.configure({ mode: 'serial', timeout: 120_000 });

test.describe('Large downloads', () => {
  let community: { id: string };
  let channel: { id: string };
  let token: string;
  let big: { fileId: string; messageId: string };
  let gone: { fileId: string; messageId: string };

  const auth = () => ({ Authorization: `Bearer ${token}` });

  /** A message with a file of the channel. */
  async function attach(request: APIRequestContext, name: string, buffer: Buffer) {
    const message = await sendTestMessage(request, channel.id, `file ${name}`, token);
    const upload = await request.post(`${API_BASE}/file-upload`, {
      headers: auth(),
      multipart: {
        file: { name, mimeType: 'application/zip', buffer },
        resourceType: 'MESSAGE_ATTACHMENT',
        resourceId: message.id,
      },
      timeout: 60_000,
    });
    expect(upload.ok(), await upload.text()).toBe(true);
    const fileId = ((await upload.json()) as { id: string }).id;
    const patched = await request.patch(`${API_BASE}/messages/${message.id}`, { headers: auth(), data: { attachments: [fileId] } });
    expect(patched.ok(), await patched.text()).toBe(true);
    return { fileId, messageId: message.id };
  }

  async function openChannel(page: Page) {
    await page.goto('/#/login');
    await page.locator('input[name="username"]').fill(TEST_USER.username);
    await page.locator('input[name="password"]').fill(TEST_USER.password);
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await expect(page.locator('input[name="username"]')).toHaveCount(0, { timeout: 15_000 });
    await page.goto(`/#/community/${community.id}/channel/${channel.id}`);
    await expect(page.getByRole('button', { name: /^Download big\.zip/ })).toBeVisible({ timeout: 15_000 });
  }

  test.beforeAll(async ({ request }) => {
    token = (await loginViaApi(request, TEST_USER)).accessToken;
    community = await createTestCommunity(request, { name: generateTestName('downloads') }, token);
    channel = await createTestChannel(request, community.id, { name: 'files', type: 'TEXT' }, token);
    big = await attach(request, 'big.zip', BYTES);
    gone = await attach(request, 'gone.zip', Buffer.from('soon deleted'));
  });

  test.afterAll(async ({ request }) => {
    if (community?.id) await deleteCommunity(request, community.id, token).catch(() => {});
  });

  test('a 50 MB file downloads whole, by the browser, and the page stays', async ({ page }) => {
    await openChannel(page);
    const before = page.url();
    const [download] = await Promise.all([
      page.waitForEvent('download'),
      page.getByRole('button', { name: /^Download big\.zip/ }).click(),
    ]);
    expect(download.suggestedFilename()).toBe('big.zip');
    expect(download.url()).toContain(`/file/${big.fileId}?download=1`);
    const saved = await readFile(await download.path());
    expect(saved.length).toBe(SIZE);
    expect(sha(saved)).toBe(sha(BYTES));
    expect(page.url()).toBe(before);
  });

  test('a refused download is reported and the page never navigates', async ({ page, request }) => {
    // No live updates, so the row is still there after its message is deleted.
    await page.routeWebSocket(/socket\.io/, () => {});
    await page.route('**/socket.io/**', (route) => route.abort());
    await openChannel(page);
    const tile = page.getByRole('button', { name: /^Download gone\.zip/ });
    await expect(tile).toBeVisible();
    const deleted = await request.delete(`${API_BASE}/messages/${gone.messageId}`, { headers: auth() });
    expect(deleted.ok(), await deleted.text()).toBe(true);

    const before = page.url();
    let downloads = 0;
    let navigations = 0;
    page.on('download', () => (downloads += 1));
    page.on('framenavigated', () => (navigations += 1));
    await tile.click();
    await expect(page.getByRole('region', { name: 'Notifications' }).getByText("Couldn't download gone.zip")).toBeVisible();
    expect(page.url()).toBe(before);
    expect({ downloads, navigations }).toEqual({ downloads: 0, navigations: 0 });
  });

  test('Range with If-Range continues with the right bytes; another ETag gets the whole file', async ({ page }) => {
    await openChannel(page);
    const answers = await page.evaluate(
      async ({ url, from }) => {
        const hex = async (response: Response) =>
          [...new Uint8Array(await crypto.subtle.digest('SHA-256', await response.arrayBuffer()))]
            .map((b) => b.toString(16).padStart(2, '0'))
            .join('');
        const whole = await fetch(url);
        const etag = whole.headers.get('etag') ?? '';
        const rest = await fetch(url, { headers: { Range: `bytes=${from}-`, 'If-Range': etag } });
        const other = await fetch(url, { headers: { Range: `bytes=${from}-`, 'If-Range': '"another"' } });
        const unchanged = await fetch(url, { headers: { 'If-None-Match': etag }, cache: 'no-store' });
        return {
          etag,
          rest: [rest.status, rest.headers.get('content-range'), await hex(rest)],
          other: [other.status, await hex(other)],
          unchanged: unchanged.status,
        };
      },
      { url: `${API_BASE}/file/${big.fileId}`, from: CUT },
    );
    expect(answers.etag).toBe(`"${big.fileId}-${SIZE}"`);
    expect(answers.rest).toEqual([206, `bytes ${CUT}-${SIZE - 1}/${SIZE}`, sha(BYTES.subarray(CUT))]);
    expect(answers.other).toEqual([200, sha(BYTES)]);
    expect(answers.unchanged).toBe(304);
  });

  test('a cut connection is resumed or reported, and no wrong bytes are kept', async ({ page, baseURL, browserName }) => {
    // A proxy in front of the app that drops the first download part way. Another port of the same host, so the
    // browser sends it the same cookie.
    const asked: Array<{ range?: string; ifRange?: string }> = [];
    const target = new URL(baseURL!);
    const proxy = http.createServer((incoming, outgoing) => {
      asked.push({ range: incoming.headers.range, ifRange: incoming.headers['if-range'] as string | undefined });
      const cut = asked.length === 1;
      const upstream = http.request(
        { host: target.hostname, port: target.port, path: incoming.url, headers: incoming.headers },
        (answer) => {
          outgoing.writeHead(answer.statusCode!, answer.headers);
          let sent = 0;
          answer.on('data', (chunk: Buffer) => {
            if (cut && sent >= CUT) return;
            sent += chunk.length;
            const more = outgoing.write(chunk);
            if (cut && sent >= CUT) {
              upstream.destroy();
              outgoing.write('', () => outgoing.socket?.destroy());
            } else if (!more) {
              answer.pause();
              outgoing.once('drain', () => answer.resume());
            }
          });
          answer.on('end', () => outgoing.end());
        },
      );
      upstream.on('error', () => outgoing.destroy());
      outgoing.on('close', () => upstream.destroy());
      upstream.end();
    });
    await new Promise<void>((resolve) => proxy.listen(0, resolve));
    try {
      await openChannel(page);
      const url = `http://${target.hostname}:${(proxy.address() as AddressInfo).port}${API_BASE}/file/${big.fileId}?download=1`;
      const [download] = await Promise.all([
        page.waitForEvent('download'),
        page.evaluate((href) => {
          const link = document.createElement('a');
          link.href = href;
          link.download = 'big.zip';
          document.body.append(link);
          link.click();
          link.remove();
        }, url),
      ]);
      const failure = await download.failure();
      const saved = failure === null ? await readFile(await download.path()) : null;
      const resumed = asked.filter((a) => a.range !== undefined);
      const outcome = `${browserName}: ${saved === null ? `failed (${failure})` : `finished with ${saved.length} of ${SIZE} bytes`}; ${asked.length} requests; ${JSON.stringify(resumed)}`;
      test.info().annotations.push({ type: 'cut connection', description: outcome });
      console.warn(outcome);
      // Whatever was kept is the file's own beginning.
      if (saved !== null) expect(sha(saved)).toBe(sha(BYTES.subarray(0, saved.length)));
      // Playwright's WebKit keeps a cut download as a finished one, which no header of ours can change (the length
      // was announced); the others resume it or report it.
      if (saved !== null && browserName !== 'webkit') expect(saved.length).toBe(SIZE);
      // A browser that asked for the rest named the file it had.
      for (const again of resumed) expect(again.ifRange).toBe(`"${big.fileId}-${SIZE}"`);
    } finally {
      proxy.closeAllConnections();
      proxy.close();
    }
  });
});
