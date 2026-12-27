import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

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
  for (const file of [
    'header',
    'seal',
    'message',
    'file',
    'record',
    'note',
    'recovery',
    'scan',
  ]) {
    expect(text, `${browserName}: ${text}`).toMatch(
      new RegExp(`${file}: \\d+ good, \\d+ bad, \\d+ passed, \\d+ skipped, 0 failed`),
    );
  }
  expect(text, `${browserName}: ${text}`).toMatch(
    /total: \d+\/\d+, 0 failed, \d+ skipped/,
  );
});
