/**
 * The shared signed-device-list golden vectors, run in the backend's Jest.
 * The same cases run in the web app's Vitest (frontend/src/__tests__/e2ee).
 */
import { readFileSync } from 'fs';
import { join } from 'path';
import { vectorTests } from '../../../shared/fixtures/e2ee/vectorCases';
import type { VectorsFile } from '../../../shared/fixtures/e2ee/vectorBuilder';

const vectors = JSON.parse(
  readFileSync(
    join(__dirname, '../../../native/crates/semaphore-e2ee/tests/vectors.json'),
    'utf8',
  ),
) as VectorsFile;

describe('shared e2ee device list vectors', () => {
  for (const test of vectorTests(vectors)) {
    it(test.name, async () => {
      await test.run();
    });
  }
});
