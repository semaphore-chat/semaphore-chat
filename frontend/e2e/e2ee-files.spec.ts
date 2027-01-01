/**
 * Files in an encrypted 1:1: two people against a real server with encrypted DMs on. One sends a picture, a video
 * and a PDF; the other sees and saves them; the server's rows and stored bytes say nothing of them. Then an edit, a
 * failed upload, a reload in mid upload, and a chat turned on while a readable file goes up.
 *
 * Run: scripts/run-e2e.sh e2ee-files
 */
import { readFile } from 'node:fs/promises';
import type { APIRequestContext, Browser, Page } from '@playwright/test';
import { test, expect, openSession, API_BASE } from './fixtures';
import { registerFreshUser, type FreshUser } from './fixtures/lounge';
import { holdEncryptedDms, releaseEncryptedDms } from './fixtures/encryptedDms';
import type { E2eeSnapshot } from '../src/e2ee/device/snapshot';
import * as words from '../src/data/chat/encryptionWords';

test.describe.configure({ mode: 'default', timeout: 180_000 });

const EVENTUAL = { timeout: 30_000 };
const WIDE = { width: 1440, height: 900 };
/** A variable, so that TypeScript does not look for the module from here. */
const MODULE = '/src/e2ee/device/index.ts';
type Engine = typeof import('../src/e2ee/device');

const listed = (page: Page) =>
  expect
    .poll(
      async () =>
        (await page.evaluate(
          async (path) => ((await import(/* @vite-ignore */ path)) as Engine).getE2eeSnapshot() as E2eeSnapshot,
          MODULE,
        )).phase,
      EVENTUAL,
    )
    .toBe('listed');

const list = (page: Page) => page.getByRole('list', { name: 'Messages' });
const row = (page: Page, text: string) => list(page).getByRole('article').filter({ hasText: text });

async function turnOn(page: Page) {
  const press = page.getByRole('button', { name: words.TURN_ON_ROW }).first();
  const beside = await press.waitFor({ timeout: 10_000 }).then(() => true, () => false);
  if (!beside) await page.getByRole('button', { name: 'Details', exact: true }).click();
  await press.click(EVENTUAL);
  await page.getByRole('dialog').getByRole('button', { name: words.ASK_ON_BUTTON }).click();
}

const marked = (page: Page) =>
  expect(page.getByRole('button', { name: words.ENCRYPTED, exact: true })).toBeVisible(EVENTUAL);

/** Two new people and their conversation, each with it on screen. */
async function pair(browser: Browser, request: APIRequestContext, encrypted = true) {
  const one: FreshUser = await registerFreshUser(request);
  const two: FreshUser = await registerFreshUser(request);
  const created = await request.post(`${API_BASE}/direct-messages`, {
    data: { userIds: [two.id], isGroup: false },
    headers: { Authorization: `Bearer ${one.token}` },
  });
  expect(created.ok()).toBeTruthy();
  const chat = (await created.json()).id as string;
  const a = await openSession(browser, one, WIDE);
  const b = await openSession(browser, two, WIDE);
  await listed(a.page);
  await listed(b.page);
  await a.page.goto(`/#/direct-messages/${chat}`);
  await b.page.goto(`/#/direct-messages/${chat}`);
  if (encrypted) {
    await turnOn(a.page);
    await marked(a.page);
    await marked(b.page);
  }
  return { one, two, chat, a, b };
}

interface Picked {
  name: string;
  mimeType: string;
  buffer: Buffer;
}

const MARK = 'zebra-ledger';
const pdf = (name = 'zebra-plan.pdf'): Picked => ({
  name,
  mimeType: 'application/pdf',
  buffer: Buffer.from(`%PDF-1.4\n${`${MARK}\n`.repeat(200)}`),
});

/** A large picture and a short video, made by the browser itself. */
async function drawn(page: Page): Promise<{ picture: Picked; video: Picked }> {
  const made = await page.evaluate(async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 1200;
    canvas.height = 800;
    const context = canvas.getContext('2d')!;
    const paint = (frame: number) => {
      context.fillStyle = frame % 2 ? '#6FB1F5' : '#FFA366';
      context.fillRect(0, 0, 1200, 800);
    };
    paint(0);
    const url = canvas.toDataURL('image/png');
    const recorder = new MediaRecorder(canvas.captureStream(30), { mimeType: 'video/webm' });
    const parts: Blob[] = [];
    recorder.ondataavailable = (event) => parts.push(event.data);
    const stopped = new Promise((resolve) => (recorder.onstop = resolve));
    recorder.start();
    for (let frame = 0; frame < 45; frame++) {
      paint(frame);
      await new Promise(requestAnimationFrame);
    }
    recorder.stop();
    await stopped;
    const video = await new Promise<string>((resolve) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result as string);
      reader.readAsDataURL(new Blob(parts, { type: 'video/webm' }));
    });
    return { picture: url, video };
  });
  const bytes = (url: string) => Buffer.from(url.slice(url.indexOf(',') + 1), 'base64');
  return {
    picture: { name: 'zebra-photo.png', mimeType: 'image/png', buffer: bytes(made.picture) },
    video: { name: 'zebra-clip.webm', mimeType: 'video/webm', buffer: bytes(made.video) },
  };
}

async function send(page: Page, field: string, text: string, files: Picked[]) {
  await page.getByTestId('chat-composer-file-input').setInputFiles(files);
  await page.getByRole('textbox', { name: field }).fill(text);
  await page.getByRole('button', { name: 'Send message' }).click();
}

const download = (page: Page, name: string) => page.getByRole('button', { name: new RegExp(`^Download ${name}`) });

async function saved(page: Page, name: string): Promise<Buffer> {
  const coming = page.waitForEvent('download');
  await download(page, name).click();
  return readFile(await (await coming).path());
}

interface Row {
  sealed?: string;
  attachments: unknown[];
}

async function serverRows(request: APIRequestContext, chat: string, who: FreshUser): Promise<Row[]> {
  const response = await request.get(`${API_BASE}/messages/group/${chat}`, {
    headers: { Authorization: `Bearer ${who.token}` },
  });
  expect(response.ok()).toBeTruthy();
  return (await response.json()).messages as Row[];
}

/** The ids the server gave the page's uploads, from now on. */
function uploaded(page: Page): string[] {
  const ids: string[] = [];
  page.on('response', async (response) => {
    if (response.url().endsWith('/api/file-upload') && response.ok()) ids.push((await response.json()).id);
  });
  return ids;
}

/** The server's messages, file rows and stored bytes say nothing of the files. */
async function expectOpaque(request: APIRequestContext, chat: string, who: FreshUser, ids: string[], count: number) {
  expect(JSON.stringify(await serverRows(request, chat, who))).not.toMatch(/zebra|application\/pdf|image\/png|video\/webm/);
  await expect.poll(() => ids.length).toBe(count);
  const headers = { Authorization: `Bearer ${who.token}` };
  for (const id of ids) {
    const row = await request.get(`${API_BASE}/file/${id}/metadata`, { headers });
    expect(await row.json()).toMatchObject({ filename: 'file', mimeType: 'application/octet-stream' });
    const stored = await request.get(`${API_BASE}/file/${id}`, { headers });
    expect(stored.ok()).toBeTruthy();
    const bytes = (await stored.body()).toString('latin1');
    expect(bytes).not.toContain(MARK);
    expect(bytes.slice(0, 64)).not.toMatch(/PNG|PDF|WEBP|webm/);
  }
}

test.describe('Files in an encrypted chat', () => {
  test.beforeAll(async ({ request }) => {
    test.setTimeout(10 * 60_000);
    await holdEncryptedDms(request);
  });
  test.afterAll(async ({ request }) => releaseEncryptedDms(request));

  test('a picture, a video and a PDF arrive, and stay through an edit', async ({ browser, request }) => {
    const { two, chat, a, b } = await pair(browser, request);
    const field = words.encryptedMessageTo(two.username);
    const { picture, video } = await drawn(a.page);
    const ids = uploaded(a.page);
    await send(a.page, field, 'three things', [picture, video, pdf()]);

    const shows = async (page: Page, text: string) => {
      const message = row(page, text);
      await expect(message.getByRole('button', { name: 'Open image zebra-photo.png' }).locator('img')).toBeVisible(EVENTUAL);
      await expect(message.getByRole('button', { name: /^Play video zebra-clip\.webm/ })).toBeVisible(EVENTUAL);
      await expect(message.getByRole('button', { name: /^Download zebra-plan\.pdf/ })).toBeVisible(EVENTUAL);
    };
    await shows(b.page, 'three things');
    await shows(a.page, 'three things');
    expect(await saved(b.page, 'zebra-plan.pdf')).toEqual(pdf().buffer);
    // The picture and its thumbnail, the video and its thumbnail, the PDF
    await expectOpaque(request, chat, two, ids, 5);

    await row(a.page, 'three things').hover();
    await row(a.page, 'three things').getByRole('button', { name: 'More actions' }).click();
    await a.page.getByRole('menuitem', { name: 'Edit message' }).click();
    const edit = list(a.page).getByRole('textbox');
    await edit.fill('three new things');
    await edit.press('Enter');
    await shows(b.page, 'three new things');
    await b.page.reload();
    await shows(b.page, 'three new things');
    expect(await saved(b.page, 'zebra-plan.pdf')).toEqual(pdf().buffer);

    await a.context.close();
    await b.context.close();
  });

  test('a failed upload is retried, and a reload in mid upload leaves no message', async ({ browser, request }) => {
    const { two, chat, a, b } = await pair(browser, request);
    const field = words.encryptedMessageTo(two.username);

    await a.page.route('**/api/file-upload', (route) => route.abort(), { times: 1 });
    await send(a.page, field, 'second try', [pdf()]);
    const retry = a.page.getByRole('button', { name: 'Retry uploading zebra-plan.pdf' });
    await expect(retry).toBeVisible(EVENTUAL);
    expect(await serverRows(request, chat, two)).toEqual([]);
    await retry.click();
    await expect(row(b.page, 'second try')).toBeVisible(EVENTUAL);
    expect(await saved(b.page, 'zebra-plan.pdf')).toEqual(pdf().buffer);

    let held = 0;
    await a.page.route('**/api/file-upload', () => void (held += 1));
    await send(a.page, field, 'never arrives', [pdf('zebra-lost.pdf')]);
    await expect.poll(() => held, EVENTUAL).toBe(1);
    // The page asks before it is left
    a.page.once('dialog', (dialog) => void dialog.accept());
    await a.page.reload();
    await expect(row(a.page, 'second try')).toBeVisible(EVENTUAL);
    await expect(row(a.page, 'never arrives')).toHaveCount(0);
    expect(await serverRows(request, chat, two)).toHaveLength(1);

    await a.context.close();
    await b.context.close();
  });

  test('turned on while a readable file goes up: it is sent again, encrypted', async ({ browser, request }) => {
    const { two, chat, a, b } = await pair(browser, request, false);
    let release: () => void = () => {};
    const held = new Promise<void>((resolve) => (release = resolve));
    await a.page.route(
      '**/api/file-upload',
      async (route) => {
        await held;
        await route.continue();
      },
      { times: 1 },
    );
    await send(a.page, 'Message', 'midway words', [pdf()]);
    await expect(row(b.page, 'midway words')).toBeVisible(EVENTUAL);

    await turnOn(a.page);
    await marked(a.page);
    release();
    await expect(a.page.getByText(words.FILE_CHAT_ENCRYPTED).first()).toBeVisible(EVENTUAL);
    await a.page.getByRole('button', { name: 'Retry uploading zebra-plan.pdf' }).click();
    await expect(download(b.page, 'zebra-plan.pdf')).toBeVisible(EVENTUAL);
    expect(await saved(b.page, 'zebra-plan.pdf')).toEqual(pdf().buffer);

    // The old message stays with its words and no file; the new one is encrypted
    const rows = await serverRows(request, chat, two);
    expect(rows.map((one) => !!one.sealed).sort()).toEqual([false, true]);
    expect(rows.flatMap((one) => one.attachments)).toEqual([]);

    await a.context.close();
    await b.context.close();
  });
});
