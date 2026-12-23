/**
 * The one answer to "which conversation is on screen", for both designs: set from the router
 * (shell/useTrackViewedConversation) and read by the alerts, the unread bump and the auto-mark-read of
 * notifications. A module store, because the socket-hub handlers run outside React.
 */

export interface ViewedConversation {
  channelId: string | null;
  directMessageGroupId: string | null;
  /** The open thread's parent message id, if a thread is open. */
  threadId: string | null;
  /** The thread covers the conversation (phone and compact widths) instead of sitting beside it. */
  threadCovers: boolean;
}

export const NOTHING_VIEWED: ViewedConversation = {
  channelId: null,
  directMessageGroupId: null,
  threadId: null,
  threadCovers: false,
};

/** What a message or a notification says about where it is. */
export interface ConversationTarget {
  channelId?: string | null;
  directMessageGroupId?: string | null;
  /** Set for a thread reply. */
  parentMessageId?: string | null;
}

/** The thread a screen says it shows itself (the classic design opens one without naming it in the URL). */
export interface ShownThread {
  channelId: string;
  threadId: string | null;
  threadCovers: boolean;
}

let routed = NOTHING_VIEWED;
let shownThread: ShownThread | null = null;
let viewed = NOTHING_VIEWED;
let revision = 0;
const listeners = new Set<() => void>();

function publish(): void {
  const own = shownThread && shownThread.channelId === routed.channelId ? shownThread : null;
  viewed = own ? { ...routed, threadId: own.threadId, threadCovers: own.threadCovers } : routed;
  revision += 1;
  listeners.forEach((listener) => listener());
}

export function setViewedConversation(next: ViewedConversation): void {
  routed = next;
  publish();
}

/** Overrides the router's thread for that channel; null hands the answer back to the router. */
export function setShownThread(next: ShownThread | null): void {
  shownThread = next;
  publish();
}

/** Changes whenever the answer may have: a `useSyncExternalStore` snapshot. */
export function viewedRevision(): number {
  return revision;
}

export function subscribeViewedConversation(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Conversations whose list is at the live bottom: a new row there is seen as it arrives. */
const atPresent = new Set<string>();

export function setListAtPresent(conversationId: string, at: boolean): void {
  if (at) atPresent.add(conversationId);
  else atPresent.delete(conversationId);
}

/** Conversations whose load failed: an error is shown in place of the messages. */
const failed = new Set<string>();

export function setListFailed(conversationId: string, value: boolean): void {
  if (failed.has(conversationId) === value) return;
  if (value) failed.add(conversationId);
  else failed.delete(conversationId);
  publish();
}

/** Whether the target is shown, whether or not the window has focus. */
export function isOnScreen({ channelId, directMessageGroupId, parentMessageId }: ConversationTarget): boolean {
  const same =
    (!!channelId && viewed.channelId === channelId) ||
    (!!directMessageGroupId && viewed.directMessageGroupId === directMessageGroupId);
  if (!same) return false;
  if (!parentMessageId && failed.has((channelId || directMessageGroupId)!)) return false;
  // A thread reply shows only in its open thread; anything else is hidden under a covering one.
  return parentMessageId ? parentMessageId === viewed.threadId : !viewed.threadCovers;
}

/** Shown, and the user is looking: the window is visible and has focus. */
export function isViewedAndFocused(target: ConversationTarget): boolean {
  return document.hasFocus() && document.visibilityState === 'visible' && isOnScreen(target);
}

/**
 * Whether a new message will be seen as it arrives: viewed, focused, and its list at the live bottom. A reader
 * scrolled up in the history, or in a window around an older message, has not seen it.
 */
export function isNewMessageSeen(target: ConversationTarget): boolean {
  const id = target.channelId || target.directMessageGroupId;
  return !!id && atPresent.has(id) && isViewedAndFocused(target);
}
