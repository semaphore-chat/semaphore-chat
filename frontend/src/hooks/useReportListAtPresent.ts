import { useLayoutEffect } from 'react';
import { setListAtPresent, setListFailed } from '../utils/activeContextTracking';

/**
 * Says whether this conversation's list is at its live bottom, for the unread bump (messageHandlers), and whether
 * its load failed, so that it is not taken to be on screen.
 */
export function useReportListAtPresent(conversationId: string | undefined, atPresent: boolean, failed = false): void {
  useLayoutEffect(() => {
    if (!conversationId || !failed) return;
    setListFailed(conversationId, true);
    return () => setListFailed(conversationId, false);
  }, [conversationId, failed]);
  useLayoutEffect(() => {
    if (!conversationId) return;
    setListAtPresent(conversationId, atPresent);
    return () => setListAtPresent(conversationId, false);
  }, [conversationId, atPresent]);
}
