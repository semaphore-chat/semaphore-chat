/**
 * useComposerDraft
 *
 * Composer text that survives the composer unmounting. On mobile, leaving a
 * chat (switching tabs, opening a profile) unmounts MessageInput; without this
 * the half-written message would be lost.
 *
 * Drafts are kept per conversation (channel or DM) in sessionStorage, so they
 * last for the tab's session but never outlive it or leak to other devices.
 * Every storage access is wrapped in try/catch: in private windows or with
 * blocked site data the hook degrades to plain component state.
 */

import { useCallback, useEffect, useState } from 'react';

const STORAGE_PREFIX = 'semaphore:composerDraft:';

/** The sessionStorage key a draft for `draftKey` is stored under. */
export function composerDraftStorageKey(draftKey: string): string {
  return `${STORAGE_PREFIX}${draftKey}`;
}

/** Removes every saved composer draft (e.g. between sandbox stories). */
export function clearComposerDrafts(): void {
  try {
    for (let i = sessionStorage.length - 1; i >= 0; i--) {
      const key = sessionStorage.key(i);
      if (key?.startsWith(STORAGE_PREFIX)) sessionStorage.removeItem(key);
    }
  } catch {
    // Storage unavailable: nothing was saved.
  }
}

function readDraft(draftKey: string): string {
  try {
    return sessionStorage.getItem(composerDraftStorageKey(draftKey)) ?? '';
  } catch {
    return '';
  }
}

function writeDraft(draftKey: string, text: string): void {
  try {
    const storageKey = composerDraftStorageKey(draftKey);
    if (text) {
      sessionStorage.setItem(storageKey, text);
    } else {
      sessionStorage.removeItem(storageKey);
    }
  } catch {
    // Storage unavailable (private mode, quota, blocked): keep in-memory only.
  }
}

type DraftState = { key: string; text: string };

type DraftRestorer = (text: string) => void;

/** Mounted composers by draft key, so a failed detached send can put its text back. */
const activeDrafts = new Map<string, Set<DraftRestorer>>();

/**
 * Puts `text` back into the composer for `draftKey` when it is still empty:
 * the text of a message whose send failed without an optimistic row (a
 * detached list, #833). Newer text the reader typed meanwhile is never
 * overwritten; with no composer mounted, the saved draft is restored only if
 * it is still empty.
 */
export function restoreComposerDraftIfEmpty(draftKey: string, text: string): void {
  if (!text) return;
  const restorers = activeDrafts.get(draftKey);
  if (restorers && restorers.size > 0) {
    for (const restore of restorers) restore(text);
    return;
  }
  if (!readDraft(draftKey)) writeDraft(draftKey, text);
}

/**
 * Returns `[text, setText, clearDraft]` for the conversation named by
 * `draftKey` (e.g. `channel:<id>` or `dm:<id>`). Changing the key swaps in
 * that conversation's saved draft; the previous one stays saved.
 */
export function useComposerDraft(
  draftKey: string,
): [string, (text: string) => void, () => void] {
  const [state, setState] = useState<DraftState>(() => ({
    key: draftKey,
    text: readDraft(draftKey),
  }));

  // Same composer, different conversation: load that conversation's draft.
  // Adjusting state during render avoids a frame showing the old text.
  let current = state;
  if (state.key !== draftKey) {
    current = { key: draftKey, text: readDraft(draftKey) };
    setState(current);
  }

  const setText = useCallback(
    (text: string) => {
      setState({ key: draftKey, text });
    },
    [draftKey],
  );

  const clearDraft = useCallback(() => {
    writeDraft(draftKey, '');
    setState({ key: draftKey, text: '' });
  }, [draftKey]);

  // Persist after commit so StrictMode double renders stay side-effect free.
  useEffect(() => {
    writeDraft(state.key, state.text);
  }, [state]);

  useEffect(() => {
    const restore: DraftRestorer = (text) => {
      setState((prev) =>
        prev.key === draftKey && prev.text === '' ? { key: draftKey, text } : prev,
      );
    };
    let restorers = activeDrafts.get(draftKey);
    if (!restorers) {
      restorers = new Set();
      activeDrafts.set(draftKey, restorers);
    }
    restorers.add(restore);
    return () => {
      restorers.delete(restore);
      if (restorers.size === 0) activeDrafts.delete(draftKey);
    };
  }, [draftKey]);

  return [current.text, setText, clearDraft];
}
