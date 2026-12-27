import { useEffect, useState } from 'react';
import { ServerEvents } from '@semaphore-chat/shared';
import { usePublicSettings } from '../data/auth';
import {
  e2eeKeepsChats,
  e2eeListChanged,
  e2eeNudge,
  e2eeReconnected,
  e2eeRecordsChanged,
  e2eeResume,
  startE2ee,
} from '../e2ee/device';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { getAccessTokenUserId } from '../utils/tokenService';
import { useSocket } from './useSocket';

/**
 * Runs this browser's encryption device while the server has encrypted chats on,
 * or this browser keeps chats of the user: a server that says they are off must
 * not make an encrypted chat readable. Has it read again when something changed
 * or the connection came back.
 */
export function useE2eeEngine(): void {
  const settings = usePublicSettings();
  const userId = getAccessTokenUserId();
  const socket = useSocket();
  const on = settings?.encryptedDms === true;
  const off = settings !== undefined && !on;
  /** The user this browser was found to keep chats of. */
  const [kept, setKept] = useState<string | null>(null);
  const run = on || (off && kept !== null && kept === userId);

  useEffect(() => {
    if (!off || !userId) return;
    let current = true;
    void e2eeKeepsChats(userId).then((keeps) => {
      if (current) setKept(keeps ? userId : null);
    });
    return () => {
      current = false;
    };
  }, [off, userId]);

  useEffect(() => {
    if (!run || !userId) return;
    return startE2ee(userId);
  }, [run, userId]);

  useEffect(() => {
    const looked = () => {
      if (document.visibilityState === 'visible') e2eeResume();
    };
    window.addEventListener('online', e2eeReconnected);
    document.addEventListener('visibilitychange', looked);
    socket?.on('connect', e2eeReconnected);
    return () => {
      window.removeEventListener('online', e2eeReconnected);
      document.removeEventListener('visibilitychange', looked);
      socket?.off('connect', e2eeReconnected);
    };
  }, [socket]);

  useServerEvent(ServerEvents.E2EE_DEVICE_WAITING, e2eeNudge);
  useServerEvent(ServerEvents.E2EE_DEVICE_ADDED, e2eeNudge);
  useServerEvent(ServerEvents.E2EE_LIST_CHANGED, ({ userId: changed }) => e2eeListChanged(changed));
  useServerEvent(ServerEvents.DM_ENCRYPTION_CHANGED, ({ directMessageGroupId }) =>
    e2eeRecordsChanged(directMessageGroupId),
  );
}
