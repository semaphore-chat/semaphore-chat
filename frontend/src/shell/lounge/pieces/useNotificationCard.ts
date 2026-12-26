/**
 * The one card about notifications after installing: shown in the installed app while the permission was never asked
 * for, and gone for good once pressed or closed. Nothing is asked without the press.
 */
import { useState } from 'react';
import { useToasts } from '../../../kit';
import { useInstallPrompt } from '../../../hooks/useInstallPrompt';
import { usePushNotifications } from '../../../hooks/usePushNotifications';
import { getNotificationPermission, requestNotificationPermission, supportsNotifications } from '../../../utils/notifications';
import { isIPhone } from '../../../utils/iphone';
import type { ShellBannersModel } from './shellBannersModel';

export const NOTIFICATION_CARD_KEY = 'notifications-card-dismissed';

function wasDismissed(): boolean {
  try {
    return localStorage.getItem(NOTIFICATION_CARD_KEY) !== null;
  } catch {
    return false;
  }
}

export function useNotificationCard(): NonNullable<ShellBannersModel['notifications']> | null {
  const { isInstalled } = useInstallPrompt();
  const toasts = useToasts();
  const [done, setDone] = useState(wasDismissed);
  const eligible = isInstalled && !done && supportsNotifications() && getNotificationPermission() === 'default';
  const push = usePushNotifications({ enabled: eligible });
  if (!eligible || push.isLoading) return null;

  const dismiss = () => {
    try {
      localStorage.setItem(NOTIFICATION_CARD_KEY, '1');
    } catch {
      // Storage unavailable: gone for this page only.
    }
    setDone(true);
  };

  return {
    iphone: isIPhone(),
    onDismiss: dismiss,
    // Called from the press itself: an iPhone asks only then.
    onEnable: () => {
      if (!push.isSupported || !push.isServerEnabled) {
        void requestNotificationPermission().finally(dismiss);
        return;
      }
      void push.subscribe().then((subscribed) => {
        if (!subscribed && getNotificationPermission() === 'granted') {
          toasts.show({ tone: 'danger', message: "Couldn't turn on notifications. Try again in Settings > Notifications." });
        }
        dismiss();
      });
    },
  };
}
