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
import sessionRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/session.json?raw';
import {
  MINIMUMS,
  runFormatVectors,
  VECTOR_FILES,
  type FormatVectors,
} from './vectorRunner';
import { WRITER_SKIPS } from './writerSkips';

const vectors: FormatVectors = {
  header: JSON.parse(headerRaw) as FormatVectors['header'],
  seal: JSON.parse(sealRaw) as FormatVectors['seal'],
  message: JSON.parse(messageRaw) as FormatVectors['message'],
  file: JSON.parse(fileRaw) as FormatVectors['file'],
  record: JSON.parse(recordRaw) as FormatVectors['record'],
  note: JSON.parse(noteRaw) as FormatVectors['note'],
  recovery: JSON.parse(recoveryRaw) as FormatVectors['recovery'],
  scan: JSON.parse(scanRaw) as FormatVectors['scan'],
  session: JSON.parse(sessionRaw) as FormatVectors['session'],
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

  it('skips exactly the writers that are pinned by name', async () => {
    const result = await runFormatVectors(vectors);
    const names: Record<string, string[]> = {};
    for (const skip of result.skipped) (names[skip.file] ??= []).push(skip.name);
    expect(names).toEqual(WRITER_SKIPS);
  });

  it('has a runner for every file in the vector folder', () => {
    const folder = '../../../../native/crates/semaphore-e2ee/tests/vectors/';
    // Not formats: the script that makes them, and the cases of the chat rules with their model.
    const others = ['formats.py', 'rules.json', 'rules_model.py'];
    const found = Object.keys(
      import.meta.glob('../../../../native/crates/semaphore-e2ee/tests/vectors/*', {
        query: '?raw',
      }),
    )
      .map((path) => path.slice(folder.length))
      .filter((name) => !others.includes(name))
      .sort();
    expect(found).toEqual(VECTOR_FILES.map((name) => `${name}.json`).sort());
  });
});
