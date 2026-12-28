/** A file of an encrypted message as something on screen reads it: held while shown, opened once wanted. Headless. */
import { useEffect, useSyncExternalStore } from 'react';
import { fileState, holdFile, openFile, subscribeFiles, type FilePart, type FileState } from '../../e2ee/chat/files';

const IDLE: FileState = { status: 'idle' };

/** `id`: a `sealed:` id, or null for none. `load`: fetch it if nothing was tried yet; a failure is not retried. */
export function useSealedFile(id: string | null, part: FilePart, load: boolean): FileState {
  const state = useSyncExternalStore(subscribeFiles, () => (id === null ? IDLE : fileState(id, part)));
  useEffect(() => (id === null ? undefined : holdFile(id, part)), [id, part]);
  const idle = state.status === 'idle';
  useEffect(() => {
    // The failure is in the state
    if (id !== null && load && idle) openFile(id, part).catch(() => undefined);
  }, [id, part, load, idle]);
  return state;
}
