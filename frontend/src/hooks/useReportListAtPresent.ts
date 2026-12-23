import { useLayoutEffect } from 'react';
import { setListAtPresent } from '../utils/activeContextTracking';

/** Says whether this conversation's list is at its live bottom, for the unread bump (messageHandlers). */
export function useReportListAtPresent(conversationId: string | undefined, atPresent: boolean): void {
  useLayoutEffect(() => {
    if (!conversationId) return;
    setListAtPresent(conversationId, atPresent);
    return () => setListAtPresent(conversationId, false);
  }, [conversationId, atPresent]);
}
