import { readFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import { WRITER_SKIPS } from '../src/__tests__/e2ee/writerSkips.ts';
import type {} from '../src/stories/e2ee/storedKeysHarness.ts';
import { openStory } from './story.ts';

/** How many cases a vector file holds. Playwright runs from frontend/. */
function held(file: string): { good: number; bad: number } {
  const folder = '../native/crates/semaphore-e2ee/tests/vectors';
  const doc = JSON.parse(
    readFileSync(path.resolve(process.cwd(), folder, `${file}.json`), 'utf8'),
  ) as { good: unknown[]; bad: unknown[] };
  return { good: doc.good.length, bad: doc.bad.length };
}

/**
 * Test A: every e2ee format vector through each engine's real WebCrypto
 * (Ed25519, X25519, AES-GCM, HKDF-SHA256). The Ladle page is served on
 * http://localhost:61000, a secure context.
 */
test('e2ee format vectors @engines', async ({ page, browserName }) => {
  test.setTimeout(180_000);
  await openStory(page, 'format-vectors--vectors', {
    width: 900,
    height: 700,
  });
  const root = page.locator('[data-e2ee-status]');
  await expect(root).not.toHaveAttribute('data-e2ee-status', 'running', {
    timeout: 170_000,
  });
  const status = await root.getAttribute('data-e2ee-status');
  const text = await root.innerText();
  expect(status, `${browserName}: ${text}`).toBe('done');
  let cases = 0;
  let skips = 0;
  for (const file of [
    'header',
    'seal',
    'message',
    'file',
    'record',
    'note',
    'recovery',
    'scan',
    'session',
  ]) {
    const { good, bad } = held(file);
    const skipped = WRITER_SKIPS[file]?.length ?? 0;
    cases += good + bad;
    skips += skipped;
    expect(text, `${browserName}: ${text}`).toContain(
      `${file}: ${good} good, ${bad} bad, ${good + bad} passed, ${skipped} skipped, 0 failed`,
    );
  }
  expect(text, `${browserName}: ${text}`).toContain(
    `total: ${cases}/${cases}, 0 failed, ${skips} skipped`,
  );
});

/**
 * Device keys through a real IndexedDB and a page reload, in each stored form
 * the engine can run; the last round uses the form the app would pick.
 */
test('e2ee stored device keys @engines', async ({ page, browserName }) => {
  test.setTimeout(120_000);
  const view = { width: 900, height: 500 };
  const open = async () => {
    await openStory(page, 'stored-keys--stored-keys', view);
    await page.waitForFunction(() => window.storedKeys !== undefined);
  };
  await open();
  const clones = await page.evaluate(() => window.storedKeys!.canCloneSealKey());
  const own = clones ? 'key' : 'wrapped';
  const forms = clones ? (['key', 'wrapped', null] as const) : (['wrapped', null] as const);
  for (const form of forms) {
    const made = await page.evaluate((f) => window.storedKeys!.make(f), form);
    expect(made.form, browserName).toBe(form ?? own);
    await open();
    const used = await page.evaluate((s) => window.storedKeys!.use(s), made.sealed);
    expect(used, `${browserName} ${made.form}`).toEqual({
      opened: true,
      signed: true,
      exports: [],
    });
  }
});
