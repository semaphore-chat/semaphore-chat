// Opens every built page in Chrome and fails on any page or console error. On "/" it also
// presses a Mode button and checks that the page changed.
import { spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';

const root = process.argv[2] ?? 'dist';
const serve = fileURLToPath(new URL('./serve.mjs', import.meta.url));
const errors = [];

const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
const pages = walk(root)
  .filter((f) => f.endsWith('.html'))
  .map((f) => `/${relative(root, f)}`.replace(/\.html$/, '').replace(/^\/index$/, '/'))
  .sort();
if (!pages.length) {
  console.error(`no pages in ${root}`);
  process.exit(1);
}

const port = await new Promise((resolve, reject) => {
  const probe = createServer();
  probe.on('error', reject);
  probe.listen(0, '127.0.0.1', () => {
    const address = probe.address();
    probe.close(() => resolve(address.port));
  });
});

const server = spawn(process.execPath, [serve, root, String(port)], { stdio: ['ignore', 'pipe', 'inherit'] });
let browser;
try {
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('server did not start')), 10000);
    server.once('exit', (code) => reject(new Error(`server exited with code ${code}`)));
    server.stdout.setEncoding('utf8');
    server.stdout.on('data', (chunk) => {
      if (chunk.includes(`http://localhost:${port}`)) { clearTimeout(timer); resolve(); }
    });
  });

  browser = await chromium.launch(
    process.env.SMOKE_CHROME_PATH ? { executablePath: process.env.SMOKE_CHROME_PATH } : { channel: 'chrome' },
  );
  const base = `http://localhost:${port}`;

  for (const address of pages) {
    const page = await browser.newPage();
    const pageErrors = [];
    page.on('pageerror', (e) => pageErrors.push(`page error: ${e.message}`));
    page.on('console', (msg) => { if (msg.type() === 'error') pageErrors.push(`console error: ${msg.text()}`); });
    const response = await page.goto(base + address, { waitUntil: 'load' });
    if (!response || !response.ok()) pageErrors.push(`status ${response?.status() ?? 'none'}`);
    await page.waitForLoadState('networkidle', { timeout: 5000 }).catch(() => {});
    for (const e of pageErrors) errors.push(`${address}: ${e}`);
    await page.close();
  }

  const page = await browser.newPage();
  const pageErrors = [];
  page.on('pageerror', (e) => pageErrors.push(`page error: ${e.message}`));
  page.on('console', (msg) => { if (msg.type() === 'error') pageErrors.push(`console error: ${msg.text()}`); });
  await page.goto(`${base}/`, { waitUntil: 'load' });
  await page.waitForLoadState('networkidle', { timeout: 5000 }).catch(() => {});
  const look = () => page.evaluate(() => ({
    light: document.querySelector('#lt')?.checked,
    frame: getComputedStyle(document.querySelector('.site')).getPropertyValue('--frame').trim(),
    g: document.documentElement.style.getPropertyValue('--g').trim(),
  }));
  const before = JSON.stringify(await look());
  await page.locator('[aria-label="Mode"] label', { hasText: 'Light' }).click();
  const after = JSON.stringify(await look());
  for (const e of pageErrors) errors.push(`/: ${e}`);
  if (before === after) errors.push('/: the Mode button did not change the page');
  await page.close();
} finally {
  if (browser) await browser.close();
  server.kill();
}

if (errors.length) {
  console.error(errors.join('\n'));
  console.error(`\n${errors.length} problem(s)`);
  process.exit(1);
}
console.log(`${pages.length} pages opened in Chrome: no page or console errors; the Mode button changes the page. All fine.`);
