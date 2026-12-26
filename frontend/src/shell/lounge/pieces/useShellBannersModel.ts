/** The signed-in shell's banner model, from the headless state (data/). */
import { useEffect, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { useToasts } from '../../../kit';
import { CONNECTION_GRACE_MS, useConnectionState } from '../../../data/connection';
import { dmConversationPath } from '../../../data/inbox';
import { LOUNGE_SETTINGS_FIXTURE_PATH, USER_SETTINGS_PATH } from '../../loungeRoutes';
import { useIncomingCallPrompt } from '../../../data/incomingCall';
import { useDesktopSignInBanner } from '../../../data/signInNotice';
import { useBrowserOnline } from '../../../data/pwa';
import { openInNewTab, useNativeAppNudge } from '../../../data/nativeAppNudge';
import type { ConnectionProblem, ShellBannersModel } from './shellBannersModel';
import { useBrowserBanners } from './useBrowserBanners';
import { useNotificationCard } from './useNotificationCard';

/** Settings > Notifications says itself what an iPhone needs installing for. */
const NOTIFICATION_SETTINGS = [USER_SETTINGS_PATH, LOUNGE_SETTINGS_FIXTURE_PATH].map((path) => `${path}/notifications`);

/** The connection problem, after the grace period for the server ones; the browser offline at once. */
function useConnectionProblem(): ConnectionProblem | null {
  const online = useBrowserOnline();
  const state = useConnectionState();
  const [lasting, setLasting] = useState<'connecting' | 'reconnecting' | null>(null);
  useEffect(() => {
    if (state === 'connected') {
      setLasting(null);
      return undefined;
    }
    const timer = setTimeout(() => setLasting(state), CONNECTION_GRACE_MS);
    return () => clearTimeout(timer);
  }, [state]);
  if (!online) return 'offline';
  if (state === 'connected' || lasting !== state) return null;
  return state === 'reconnecting' ? 'unreachable' : 'connecting';
}

export function useShellBannersModel(): ShellBannersModel {
  const navigate = useNavigate();
  const location = useLocation();
  const toasts = useToasts();
  const call = useIncomingCallPrompt();
  const connection = useConnectionProblem();
  const signIn = useDesktopSignInBanner();
  const browser = useBrowserBanners();
  const nativeApp = useNativeAppNudge();
  const notifications = useNotificationCard();
  return {
    incomingCall: call && {
      callerName: call.callerName,
      groupName: call.groupName,
      // The conversation the call is in (where the call has a stage while it runs), then answer it.
      onJoin: () => {
        const path = dmConversationPath(call.dmGroupId);
        if (location.pathname !== path) navigate(path);
        void call.accept().then((outcome) => {
          // The ring stays up when the join did not land, so the conversation's prompt can retry.
          if (outcome !== 'joined') {
            void toasts.show({ tone: 'danger', message: "Couldn't join the call. Try again." });
          }
        });
      },
      onDecline: call.decline,
    },
    connection,
    signIn: signIn && { message: signIn.message, onDismiss: signIn.dismiss },
    ...browser,
    install: browser.install?.ios && NOTIFICATION_SETTINGS.includes(location.pathname) ? null : browser.install,
    notifications,
    nativeApp: nativeApp && {
      title: nativeApp.download.title,
      text: nativeApp.download.text,
      onDownload: () => openInNewTab(nativeApp.download.url),
      otherPackages: nativeApp.download.otherPackages && {
        label: nativeApp.download.otherPackages.label,
        onOpen: () => openInNewTab(nativeApp.download.otherPackages!.url),
      },
      onDismiss: nativeApp.dismiss,
    },
  };
}
