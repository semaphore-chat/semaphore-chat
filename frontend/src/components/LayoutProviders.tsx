import React from "react";
import { ReplayBufferProvider } from "../contexts/ReplayBufferContext";
import { SocketHubProvider } from "../socket-hub";
import { IncomingCallProvider } from "../contexts/IncomingCallContext";
import { IncomingCallListener } from "./DirectMessage/IncomingCallListener";
import { IncomingCallBanner } from "./DirectMessage/IncomingCallBanner";
import { useNotificationSideEffects } from "../hooks/useNotificationSideEffects";
import { useFriendRequestAlerts } from "../hooks/useFriendRequestAlerts";
import { useVoicePresenceSounds } from "../hooks/useVoicePresenceSounds";
import { useDmCallRingFeed } from "../data/dmCallRing";

/** Inner component that uses hooks requiring SocketHubProvider context */
const LayoutHooksBridge: React.FC = () => {
  // Notification side effects (sounds, desktop notifications, Electron click)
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

  return null;
};

/**
 * Provider stack shared by all three Layout branches (mobile/tablet/desktop):
 * ReplayBufferProvider > SocketHubProvider > IncomingCallProvider, plus the
 * hooks/UI that need to live inside that provider tree.
 */
export const LayoutProviders: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <ReplayBufferProvider>
    <SocketHubProvider>
      <IncomingCallProvider>
        <LayoutHooksBridge />
        <IncomingCallListener />
        <IncomingCallBanner />
        {children}
      </IncomingCallProvider>
    </SocketHubProvider>
  </ReplayBufferProvider>
);

export default LayoutProviders;
