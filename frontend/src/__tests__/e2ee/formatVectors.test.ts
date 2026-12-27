// @vitest-environment node
/**
 * Every format vector, replayed through the shared readers and the web crypto
 * writers and readers. Node's WebCrypto provides Ed25519 and X25519.
 */
import { describe, expect, it } from 'vitest';
import fileRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/file.json?raw';
import headerRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/header.json?raw';
import messageRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/message.json?raw';
import noteRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/note.json?raw';
import recoveryRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/recovery.json?raw';
import recordRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/record.json?raw';
import scanRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/scan.json?raw';
import sealRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/seal.json?raw';
import {
  MINIMUMS,
  runFormatVectors,
  type FormatVectors,
} from './vectorRunner';

const vectors: FormatVectors = {
  header: JSON.parse(headerRaw) as FormatVectors['header'],
  seal: JSON.parse(sealRaw) as FormatVectors['seal'],
  message: JSON.parse(messageRaw) as FormatVectors['message'],
  file: JSON.parse(fileRaw) as FormatVectors['file'],
  record: JSON.parse(recordRaw) as FormatVectors['record'],
  note: JSON.parse(noteRaw) as FormatVectors['note'],
  recovery: JSON.parse(recoveryRaw) as FormatVectors['recovery'],
  scan: JSON.parse(scanRaw) as FormatVectors['scan'],
};

describe('e2ee format vectors', () => {
  it('has the minimum number of cases in every file', () => {
    for (const [file, min] of Object.entries(MINIMUMS)) {
      const doc = vectors[file as keyof FormatVectors];
      expect(doc.good.length, `${file} good`).toBeGreaterThanOrEqual(min.good);
      expect(doc.bad.length, `${file} bad`).toBeGreaterThanOrEqual(min.bad);
    }
  });

  it('passes every case', async () => {
    const result = await runFormatVectors(vectors);
    const failures = result.failures
      .map((one) => `${one.file} / ${one.name}: ${one.error}`)
      .join('\n');
    expect(failures).toBe('');
    expect(result.passed).toBe(result.totalCases);
    for (const file of result.files) {
      expect(file.skipped.every((one) => one.file === file.file)).toBe(true);
    }
  });

  it('lists every case whose writer input is absent or has no writer', async () => {
    const result = await runFormatVectors(vectors);
    for (const skip of result.skipped) {
      expect(
        skip.reason === 'no writer input' ||
          skip.reason.startsWith('kind ') && skip.reason.endsWith(' has no writer'),
        `${skip.file} / ${skip.name}: ${skip.reason}`,
      ).toBe(true);
    }
  });
});
