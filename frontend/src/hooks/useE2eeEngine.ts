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
  e2eeSocket,
  startE2ee,
  type KeptChats,
} from '../e2ee/device';
import { resetE2eeNeed, setE2eeNeed } from '../e2ee/device/need';
import { rememberedSetting, rememberSetting } from '../e2ee/device/remembered';
import { getApiBaseUrl } from '../config/env';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { getAccessTokenUserId } from '../utils/tokenService';
import { useSocket } from './useSocket';

/**
 * Runs this browser's encryption device while the server has encrypted chats on,
 * or this browser keeps chats of the user: a server that says they are off must
 * not make an encrypted chat readable. Has it read again when something changed
 * or the connection came back.
 *
 * Until the settings are answered, an "off" this server gave before counts as
 * off. An "on" counts only once answered.
 */
export function useE2eeEngine(): void {
  const settings = usePublicSettings();
  const userId = getAccessTokenUserId();
  const socket = useSocket();
  const on = settings?.encryptedDms === true;
  const server = getApiBaseUrl() || window.location.origin;
  const off = settings !== undefined ? !on : rememberedSetting(server) === false;
  const answered = settings !== undefined;
  useEffect(() => {
    if (answered) rememberSetting(server, on);
  }, [answered, server, on]);
  /** What this browser was found to keep of a user; absent until looked. */
  const [kept, setKept] = useState<{ userId: string; chats: KeptChats } | null>(null);
  // While the setting is on the engine runs; going off, it goes on until the look is done
  if (on && userId && (kept?.userId !== userId || kept.chats !== 'unknown')) {
    setKept({ userId, chats: 'unknown' });
  }
  // A look that failed does not stop it: only `nothing` says there is nothing to protect
  const run = on || (off && !!userId && kept?.userId === userId && kept.chats !== 'nothing');

  // What a DM send goes by: nothing is sent until it is known
  const nothing = off && !!userId && kept?.userId === userId && kept.chats === 'nothing';
  const need = run && userId ? 'engine' : nothing ? 'none' : 'unknown';
  useEffect(() => {
    setE2eeNeed(need);
    return resetE2eeNeed;
  }, [need, userId]);

  useEffect(() => {
    if (!off || !userId) return;
    let current = true;
    void e2eeKeepsChats(userId).then((chats) => {
      if (current) setKept({ userId, chats });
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
    e2eeSocket(() => (socket?.connected ? (socket.id ?? null) : null));
    return () => {
      e2eeSocket(() => null);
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
