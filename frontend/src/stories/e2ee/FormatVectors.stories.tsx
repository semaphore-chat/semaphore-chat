import { useEffect, useState } from 'react';
import { KitStage } from '../fixtures/kitStory';
import { Text } from '../../kit';
import {
  runFormatVectors,
  type FormatVectors,
  type VectorRunResult,
} from '../../__tests__/e2ee/vectorRunner';
import headerRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/header.json?raw';
import sealRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/seal.json?raw';
import messageRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/message.json?raw';
import fileRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/file.json?raw';
import recordRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/record.json?raw';
import noteRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/note.json?raw';
import recoveryRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/recovery.json?raw';
import scanRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/scan.json?raw';
import sessionRaw from '../../../../native/crates/semaphore-e2ee/tests/vectors/session.json?raw';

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

interface StoryState {
  status: 'running' | 'done' | 'failed' | 'error';
  error?: string;
  result?: VectorRunResult;
}

function errorText(error: unknown): string {
  if (error instanceof Error) return `${error.name}: ${error.message}`;
  return String(error);
}

async function capabilityError(): Promise<string | null> {
  const subtle = globalThis.crypto?.subtle;
  if (!subtle) {
    return 'crypto.subtle is unavailable (not a secure context)';
  }
  try {
    await subtle.generateKey('Ed25519', false, ['sign']);
  } catch (error) {
    return `Ed25519 is unavailable in this browser: ${errorText(error)}`;
  }
  try {
    await subtle.generateKey('X25519', false, ['deriveBits']);
  } catch (error) {
    return `X25519 is unavailable in this browser: ${errorText(error)}`;
  }
  return null;
}

/** Test A: every e2ee format vector through this browser's real WebCrypto. */
export const Vectors = () => {
  const [state, setState] = useState<StoryState>({ status: 'running' });
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const missing = await capabilityError();
        if (missing !== null) {
          if (!cancelled) setState({ status: 'error', error: missing });
          return;
        }
        const result = await runFormatVectors(vectors);
        if (cancelled) return;
        setState({
          status: result.failures.length === 0 ? 'done' : 'failed',
          result,
        });
      } catch (error) {
        if (!cancelled) {
          setState({
            status: 'error',
            error: `${errorText(error)} (${navigator.userAgent})`,
          });
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <KitStage mode="dark">
      <div data-e2ee-status={state.status}>
        <Text variant="title" as="h1">
          E2EE format vectors
        </Text>
        {state.status === 'running' ? (
          <Text as="div">Running...</Text>
        ) : null}
        {state.error !== undefined ? (
          <Text tone="danger" as="div">
            {state.error}
          </Text>
        ) : null}
        {state.result !== undefined ? (
          <>
            {state.result.files.map((file) => (
              <Text key={file.file} as="div">
                {`${file.file}: ${file.good} good, ${file.bad} bad, ${file.passed} passed, ${file.skipped.length} skipped, ${file.failures.length} failed`}
              </Text>
            ))}
            <Text as="div">
              {`total: ${state.result.passed}/${state.result.totalCases}, ${state.result.failures.length} failed, ${state.result.skipped.length} skipped`}
            </Text>
            {state.result.failures.map((failure) => (
              <Text key={`${failure.file}:${failure.name}`} tone="danger" as="div">
                {`${failure.file} / ${failure.name}: ${failure.error}`}
              </Text>
            ))}
          </>
        ) : null}
      </div>
    </KitStage>
  );
};
