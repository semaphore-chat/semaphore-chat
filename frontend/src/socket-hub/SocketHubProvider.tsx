import React, { useMemo } from 'react';
import { createEventBus } from './emitter';
import { SocketHubContext } from './SocketHubContext';
import { useSocketHub } from './useSocketHub';
import { useActivityDetector } from '../hooks/useActivityDetector';
import { useActiveChannelCall } from '../data/callBar';

export function SocketHubProvider({ children }: { children: React.ReactNode }) {
  const eventBus = useMemo(() => createEventBus(), []);
  // Null outside the voice providers; inside the app this is the call the handlers may hang up.
  const activeCall = useActiveChannelCall();

  useActivityDetector();
  useSocketHub(eventBus, activeCall);

  return (
    <SocketHubContext.Provider value={eventBus}>
      {children}
    </SocketHubContext.Provider>
  );
}
