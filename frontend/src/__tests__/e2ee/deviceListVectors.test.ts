// @vitest-environment node
/**
 * The shared signed-device-list golden vectors, run in the web app's Vitest.
 * Node's WebCrypto provides Ed25519; jsdom's crypto does not.
 */
import { describe, it } from 'vitest';
import { vectorTests } from '../../../../shared/fixtures/e2ee/vectorCases';
import type { VectorsFile } from '../../../../shared/fixtures/e2ee/vectorBuilder';
import vectorsRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors.json?raw';

const vectors = JSON.parse(vectorsRaw) as VectorsFile;

describe('shared e2ee device list vectors', () => {
  for (const test of vectorTests(vectors)) {
    it(test.name, async () => {
      await test.run();
    });
  }
});
