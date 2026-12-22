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
/** Whose the drafts are (a user id). */
const OWNER_KEY = 'semaphore:composerDraftOwner';

/** The sessionStorage key a draft for `draftKey` is stored under. */
export function composerDraftStorageKey(draftKey: string): string {
  return `${STORAGE_PREFIX}${draftKey}`;
}

/**
 * The session ended with its drafts kept (they are dropped if someone else
 * signs in, see claimComposerDrafts): a send still under way puts nothing back.
 */
export function endComposerDraftSession(): void {
  sessionGeneration += 1;
  restoredTexts.clear();
}

/**
 * `userId` is signed in on this tab: drop drafts that are not known to be
 * theirs, and record that what is written from now on is.
 */
export function claimComposerDrafts(userId: string): void {
  try {
    if (sessionStorage.getItem(OWNER_KEY) === userId) return;
    clearComposerDrafts();
    sessionStorage.setItem(OWNER_KEY, userId);
  } catch {
    // Storage unavailable: nothing was saved.
  }
}

/** Removes every saved composer draft (sign-out, and between sandbox stories). */
export function clearComposerDrafts(): void {
  endComposerDraftSession();
  try {
    sessionStorage.removeItem(OWNER_KEY);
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

type DraftRestorer = (merge: (current: string) => string) => void;
type FileRestorer = (files: File[]) => void;
type ReplyRestorer = (replyToId: string) => void;

/** Mounted composers by draft key, so a failed send can put its text, files and reply target back. */
const activeDrafts = new Map<string, Set<DraftRestorer>>();
const activeFileTrays = new Map<string, Set<FileRestorer>>();
const activeReplies = new Map<string, Set<ReplyRestorer>>();

/** Texts put back after a failed send, by draft key, to keep them in the order they were sent. */
const restoredTexts = new Map<string, { sent: number; text: string }[]>();
let sendCount = 0;
/** Bumped when the drafts are cleared: a send from before that belongs to an ended session. */
let sessionGeneration = 0;

function register<T>(registry: Map<string, Set<T>>, key: string, entry: T): () => void {
  const entries = registry.get(key) ?? new Set<T>();
  registry.set(key, entries);
  entries.add(entry);
  return () => {
    entries.delete(entry);
    if (entries.size === 0) registry.delete(key);
  };
}

/**
 * Call when a send starts; call the result if it fails with no optimistic row to show that on (a list detached from
 * the live edge, #833). The text goes before whatever the composer holds now, on its own line, after any failed text
 * that was sent earlier: nothing is overwritten. The files and the reply target go back only into a mounted
 * composer. Does nothing once the session that sent it has ended.
 */
export function beginComposerSend(draftKey: string) {
  const sent = ++sendCount;
  const generation = sessionGeneration;
  return (text: string, files: File[] = [], replyToId?: string): void => {
    if (generation !== sessionGeneration) return;
    if (replyToId) activeReplies.get(draftKey)?.forEach((restore) => restore(replyToId));
    if (files.length > 0) activeFileTrays.get(draftKey)?.forEach((restore) => restore(files));
    if (!text) return;

    const earlier = [...(restoredTexts.get(draftKey) ?? [])].sort((a, b) => a.sent - b.sent);
    const failed = { sent, text };
    restoredTexts.set(draftKey, [...earlier, failed]);
    const merge = (current: string) => {
      // The earlier failed texts still at the top of the composer, then whatever follows them.
      let rest = current;
      const atTop = [failed];
      for (const item of earlier) {
        if (rest !== item.text && !rest.startsWith(`${item.text}\n`)) continue;
        rest = rest.slice(item.text.length + 1);
        atTop.push(item);
      }
      const texts = atTop.sort((a, b) => a.sent - b.sent).map((item) => item.text);
      return [...texts, rest].filter(Boolean).join('\n');
    };

    const restorers = activeDrafts.get(draftKey);
    if (restorers) restorers.forEach((restore) => restore(merge));
    else writeDraft(draftKey, merge(readDraft(draftKey)));
  };
}

/** Lets a failed send put its files back into this composer's tray. */
export function useComposerFileRestore(draftKey: string, restore: FileRestorer): void {
  useEffect(() => register(activeFileTrays, draftKey, restore), [draftKey, restore]);
}

/** Lets a failed reply put its target back on this conversation's composer. */
export function useComposerReplyRestore(draftKey: string, restore: ReplyRestorer): void {
  useEffect(() => register(activeReplies, draftKey, restore), [draftKey, restore]);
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

  useEffect(
    () =>
      register<DraftRestorer>(activeDrafts, draftKey, (merge) => {
        setState((prev) => (prev.key === draftKey ? { key: draftKey, text: merge(prev.text) } : prev));
      }),
    [draftKey],
  );

  return [current.text, setText, clearDraft];
}
