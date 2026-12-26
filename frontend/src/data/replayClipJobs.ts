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

/** An error with a clip id: saved to the library, not posted. */
export type ClipJobEnd = { clipId: string } | { error: string; clipId?: string };
/** `lost`: the connection dropped and the clip isn't in the library, so its end may never be heard. */
type Listener = (end: ClipJobEnd | { lost: true }) => void;
/** The clip of a job in the library, if it is there (the end that a dropped connection took). */
type Find = () => Promise<string | undefined>;

/** Ends kept for jobs not yet heard of: the event can beat the request's own answer. */
const EARLY_KEPT = 8;

const pendingClipJobs = new Map<string, { listener: Listener | null; find?: Find }>();
const earlyEnds = new Map<string, ClipJobEnd>();

function announce(end: ClipJobEnd): void {
  if ('error' in end) showNotice(end.error, 'error');
  else showNotice('Recording saved', 'success');
}

/** Waits for `jobId`; its end goes to `listener`, else to a notice. */
export function addClipJob(jobId: string, listener: Listener | null = null, find?: Find): void {
  const early = earlyEnds.get(jobId);
  if (early === undefined) {
    pendingClipJobs.set(jobId, { listener, find });
    return;
  }
  earlyEnds.delete(jobId);
  (listener ?? announce)(early);
}

/** Nothing waits on screen for `jobId` any more: its end is a notice. */
export function unwatchClipJob(jobId: string): void {
  const job = pendingClipJobs.get(jobId);
  if (job !== undefined) job.listener = null;
}

/** After a reconnect: an end sent while the socket was down is not sent again, so look for the clips. */
export function recheckClipJobs(): void {
  for (const [jobId, { find }] of pendingClipJobs) {
    if (find === undefined) continue;
    void find()
      .catch(() => undefined)
      .then((clipId) => {
        // The event may have come while we looked
        const job = pendingClipJobs.get(jobId);
        if (job === undefined) return;
        if (clipId !== undefined) finish(jobId, { clipId });
        else job.listener?.({ lost: true });
      });
  }
}

/** Tests: no job waits. */
export function resetClipJobs(): void {
  pendingClipJobs.clear();
  earlyEnds.clear();
}

function finish(jobId: string, end: ClipJobEnd): void {
  const job = pendingClipJobs.get(jobId);
  if (job === undefined) {
    earlyEnds.set(jobId, end);
    if (earlyEnds.size > EARLY_KEPT) earlyEnds.delete(earlyEnds.keys().next().value as string);
    return;
  }
  pendingClipJobs.delete(jobId);
  (job.listener ?? announce)(end);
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
    finish(payload.jobId, { error: payload.error || 'Failed to capture replay', clipId: payload.clipId });
  });
}
