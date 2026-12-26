/**
 * The clips being made (`capture-async`): their job ids, and what to say when the ready or failed event comes. One
 * list for the page, so the event is still heard after the dialog that asked has gone. The shell listens
 * (`ShellEffects`). While the capture dialog waits for its clip it hears the end itself.
 */
import { useQueryClient } from '@tanstack/react-query';
import { ServerEvents } from '@semaphore-chat/shared';
import { showNotice } from '../contexts/noticeChannel';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { invalidateClipQueries } from '../utils/queryInvalidation';

export type ClipJobEnd = { clipId: string } | { error: string };
type Listener = (end: ClipJobEnd) => void;

/** Ends kept for jobs not yet heard of: the event can beat the request's own answer. */
const EARLY_KEPT = 8;

const pendingClipJobs = new Map<string, Listener | null>();
const earlyEnds = new Map<string, ClipJobEnd>();

function announce(end: ClipJobEnd): void {
  if ('clipId' in end) showNotice('Recording saved', 'success');
  else showNotice(end.error, 'error');
}

/** Waits for `jobId`; its end goes to `listener`, else to a notice. */
export function addClipJob(jobId: string, listener: Listener | null = null): void {
  const early = earlyEnds.get(jobId);
  if (early === undefined) {
    pendingClipJobs.set(jobId, listener);
    return;
  }
  earlyEnds.delete(jobId);
  (listener ?? announce)(early);
}

/** Nothing waits on screen for `jobId` any more: its end is a notice. */
export function unwatchClipJob(jobId: string): void {
  if (pendingClipJobs.has(jobId)) pendingClipJobs.set(jobId, null);
}

/** Tests: no job waits. */
export function resetClipJobs(): void {
  pendingClipJobs.clear();
  earlyEnds.clear();
}

function finish(jobId: string, end: ClipJobEnd): void {
  const listener = pendingClipJobs.get(jobId);
  if (listener === undefined) {
    earlyEnds.set(jobId, end);
    if (earlyEnds.size > EARLY_KEPT) earlyEnds.delete(earlyEnds.keys().next().value as string);
    return;
  }
  pendingClipJobs.delete(jobId);
  (listener ?? announce)(end);
}

export function useReplayClipJobs(): void {
  const queryClient = useQueryClient();

  useServerEvent(ServerEvents.REPLAY_CLIP_READY, (payload) => {
    invalidateClipQueries(queryClient);
    finish(payload.jobId, { clipId: payload.clipId });
  });
  useServerEvent(ServerEvents.REPLAY_CLIP_FAILED, (payload) => {
    // It may have been saved to the library without being posted
    invalidateClipQueries(queryClient);
    finish(payload.jobId, { error: payload.error || 'Failed to capture replay' });
  });
}
