/**
 * The server's "encrypted DMs" setting for a spec file. It is one setting for the whole server and spec files run in
 * parallel workers, so a file holds it from its first test to its last: the next file waits.
 */
import { mkdir, rm } from 'node:fs/promises';
import { expect, type APIRequestContext } from '@playwright/test';
import { TEST_USER } from './auth.fixture';
import { loginViaApi } from './index';

/** In Playwright's output folder, which it empties before a run: no lock outlives one. */
const LOCK = 'test-results/.encrypted-dms';
const WAIT_MS = 8 * 60_000;

async function set(request: APIRequestContext, on: boolean) {
  const { accessToken } = await loginViaApi(request, TEST_USER);
  const response = await request.patch('/api/instance/settings', {
    headers: { Authorization: `Bearer ${accessToken}` },
    data: { encryptedDms: on },
  });
  expect(response.ok()).toBeTruthy();
}

/** For `beforeAll`; give it a timeout longer than another file takes. */
export async function holdEncryptedDms(request: APIRequestContext) {
  await mkdir('test-results', { recursive: true });
  await expect
    .poll(() => mkdir(LOCK).then(() => true, () => false), { timeout: WAIT_MS, intervals: [1000] })
    .toBe(true);
  await set(request, true);
}

/** For `afterAll`. */
export async function releaseEncryptedDms(request: APIRequestContext) {
  try {
    await set(request, false);
  } finally {
    await rm(LOCK, { recursive: true, force: true });
  }
}
