/** A file of an encrypted message as something on screen reads it: held while shown, opened while wanted. Headless. */
import { useEffect, useRef, useSyncExternalStore } from 'react';
import {
  fileState,
  holdFile,
  hurryFile,
  openFile,
  subscribeFiles,
  type FilePart,
  type FileState,
} from '../../e2ee/chat/files';

const IDLE: FileState = { status: 'idle' };

interface Wanted {
  /** The person asked for it: it goes ahead of what loads by itself. */
  press?: boolean;
  /** Counts presses of "Try again": each one fetches a failed file anew. */
  again?: number;
}

/**
 * `id`: a `sealed:` id, or null for none. While `load`, it is fetched if nothing was tried yet, and the caller waits
 * for it: a load nobody waits for is canceled. A network failure is tried once more each time this starts to want the
 * file; a damaged file only on a press of "Try again".
 */
export function useSealedFile(id: string | null, part: FilePart, load: boolean, { press = false, again = 0 }: Wanted = {}): FileState {
  const state = useSyncExternalStore(subscribeFiles, () => (id === null ? IDLE : fileState(id, part)));
  useEffect(() => (id === null ? undefined : holdFile(id, part)), [id, part]);
  const tries = useRef(again);
  const pressed = useRef(press);
  pressed.current = press;
  useEffect(() => {
    const asked = tries.current !== again;
    tries.current = again;
    if (id === null || !load) return;
    const abort = new AbortController();
    let first = true;
    let waiting = false;
    const want = () => {
      if (waiting) return;
      const now = fileState(id, part);
      const retry = first && now.status === 'failed' && (now.why === 'network' || (asked && now.why === 'damaged'));
      first = false;
      if (!retry && now.status !== 'idle' && now.status !== 'loading') return;
      waiting = true;
      // The failure is in the state
      void openFile(id, part, { signal: abort.signal, press: pressed.current })
        .catch(() => undefined)
        .finally(() => {
          waiting = false;
        });
    };
    const unsubscribe = subscribeFiles(want);
    want();
    return () => {
      unsubscribe();
      abort.abort();
    };
  }, [id, part, load, again]);
  useEffect(() => {
    if (id !== null && load && press) hurryFile(id, part);
  }, [id, part, load, press]);
  return state;
}
