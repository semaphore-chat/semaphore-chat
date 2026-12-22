/**
 * The clips being made (`capture-async`): their job ids, and what to say when the ready or failed event comes. One
 * list for the page, so the event is still heard after the dialog that asked has gone. The classic capture dialog
 * listens (it stays mounted in the voice bar); in the new design the shell does (`ShellEffects`).
 */
import { useQueryClient } from '@tanstack/react-query';
import { ServerEvents } from '@semaphore-chat/shared';
import { showNotice } from '../contexts/noticeChannel';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { invalidateClipQueries } from '../utils/queryInvalidation';

const pendingClipJobs = new Set<string>();

export function addClipJob(jobId: string): void {
  pendingClipJobs.add(jobId);
}

/** Tests: no job waits. */
export function resetClipJobs(): void {
  pendingClipJobs.clear();
}

export function useReplayClipJobs(): void {
  const queryClient = useQueryClient();

  useServerEvent(ServerEvents.REPLAY_CLIP_READY, (payload) => {
    if (!pendingClipJobs.delete(payload.jobId)) return;
    invalidateClipQueries(queryClient);
    showNotice('Recording saved', 'success');
  });
  useServerEvent(ServerEvents.REPLAY_CLIP_FAILED, (payload) => {
    if (!pendingClipJobs.delete(payload.jobId)) return;
    // It may have been saved to the library without being posted
    invalidateClipQueries(queryClient);
    showNotice(payload.error || 'Failed to capture replay', 'error');
  });
}
