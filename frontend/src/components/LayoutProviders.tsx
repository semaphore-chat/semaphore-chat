import React from "react";
import { ReplayBufferProvider } from "../contexts/ReplayBufferContext";
import { SocketHubProvider } from "../socket-hub";
import { IncomingCallProvider } from "../contexts/IncomingCallContext";
import { IncomingCallListener } from "./DirectMessage/IncomingCallListener";
import { useNotificationSideEffects } from "../hooks/useNotificationSideEffects";
import { useFriendRequestAlerts } from "../hooks/useFriendRequestAlerts";
import { useVoicePresenceSounds } from "../hooks/useVoicePresenceSounds";
import { useDmCallRingFeed } from "../data/dmCallRing";
import { useE2eeEngine } from "../hooks/useE2eeEngine";
import { useE2eeOpening } from "../hooks/useE2eeOpening";

/** Inner component that uses hooks requiring SocketHubProvider context */
const LayoutHooksBridge: React.FC = () => {
  // Notification side effects (sounds, desktop notifications)
  useNotificationSideEffects({
    showDesktopNotifications: true,
    playSound: true,
  });

  // Incoming friend requests (#1251): desktop alert, taken down once answered or withdrawn
  useFriendRequestAlerts();

  // Voice presence sounds (other users joining/leaving your channel)
  useVoicePresenceSounds();

  // A new DM call rings its members for 30 s: the Lounge stage's absent tiles read "Calling…" meanwhile.
  useDmCallRingFeed();

  // This browser's keys and device list for encrypted DMs, while the server has them on.
  useE2eeEngine();
  // Encrypted messages already loaded are opened once that can be done.
  useE2eeOpening();

  return null;
};

/**
 * The signed-in app's providers, around the shell: ReplayBufferProvider > SocketHubProvider >
 * IncomingCallProvider, plus the hooks and listeners that need to live inside that tree.
 */
export const LayoutProviders: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <ReplayBufferProvider>
    <SocketHubProvider>
      <IncomingCallProvider>
        <LayoutHooksBridge />
        <IncomingCallListener />
        {children}
      </IncomingCallProvider>
    </SocketHubProvider>
  </ReplayBufferProvider>
);

export default LayoutProviders;
