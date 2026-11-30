/**
 * Whether the Lounge's voice debug sheet is open: one tiny external store so the stage's "Open debug panel" button
 * (inside `RoomConnection`'s panel), the Ctrl+Shift+D shortcut and the lazily loaded sheet (both mounted by the call
 * slot) share it without threading props through the frame.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useSyncExternalStore } from 'react';

let open = false;
const listeners = new Set<() => void>();

function notify(): void {
  listeners.forEach((listener) => listener());
}

export function isVoiceDebugSheetOpen(): boolean {
  return open;
}

export function openVoiceDebugSheet(): void {
  if (open) return;
  open = true;
  notify();
}

export function closeVoiceDebugSheet(): void {
  if (!open) return;
  open = false;
  notify();
}

export function toggleVoiceDebugSheet(): void {
  open = !open;
  notify();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The store's open state (server snapshot: closed, so a static render never opens a modal). */
export function useVoiceDebugSheetOpen(): boolean {
  return useSyncExternalStore(subscribe, isVoiceDebugSheetOpen, () => false);
}
