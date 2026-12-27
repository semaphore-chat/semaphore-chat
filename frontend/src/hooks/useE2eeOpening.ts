import { useEffect } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { bindOpening, newConnection } from '../e2ee/chat/live';
import { useSocket } from './useSocket';

/** Keeps the loaded DM rows of encrypted messages opening: see e2ee/chat/live.ts. */
export function useE2eeOpening(): void {
  const queryClient = useQueryClient();
  const socket = useSocket();
  useEffect(() => bindOpening(queryClient), [queryClient]);
  useEffect(() => {
    const again = () => void newConnection();
    socket?.on('connect', again);
    return () => {
      socket?.off('connect', again);
    };
  }, [socket]);
}
