import { useEffect } from 'react';
import { ServerEvents } from '@semaphore-chat/shared';
import { usePublicSettings } from '../data/auth';
import { e2eeListChanged, e2eeNudge, startE2ee } from '../e2ee/device';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { getAccessTokenUserId } from '../utils/tokenService';
import { useSocket } from './useSocket';

/**
 * Runs this browser's encryption device while the server has encrypted chats on,
 * and has it read again when something changed or the connection came back.
 */
export function useE2eeEngine(): void {
  const on = usePublicSettings()?.encryptedDms === true;
  const userId = getAccessTokenUserId();
  const socket = useSocket();

  useEffect(() => {
    if (!on || !userId) return;
    return startE2ee(userId);
  }, [on, userId]);

  useEffect(() => {
    window.addEventListener('online', e2eeNudge);
    socket?.on('connect', e2eeNudge);
    return () => {
      window.removeEventListener('online', e2eeNudge);
      socket?.off('connect', e2eeNudge);
    };
  }, [socket]);

  useServerEvent(ServerEvents.E2EE_DEVICE_WAITING, e2eeNudge);
  useServerEvent(ServerEvents.E2EE_DEVICE_ADDED, e2eeNudge);
  useServerEvent(ServerEvents.E2EE_LIST_CHANGED, ({ userId: changed }) => e2eeListChanged(changed));
}
