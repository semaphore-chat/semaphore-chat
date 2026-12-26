/**
 * Settings > Notifications, on `useNotificationSettingsForm`. Changes
 * are a draft: the unsaved-changes bar (`useSettingsFooter`) holds Reset and Save. The
 * browser permission, background push and the tests act at once: they are this device's, not the saved settings.
 */
import { useCallback, useEffect, useState, type JSX } from 'react';
import { Alert, Button, Icon, RadioGroup, SelectField, Stack, Switch, Text, TextField, useToasts } from '../../../../kit';
import { useNotificationSettingsForm, useTestPush, type NotificationSettingsValues } from '../../../../data/notificationSettings';
import { useNotificationPermission } from '../../../../hooks/useNotificationPermission';
import { usePushNotifications } from '../../../../hooks/usePushNotifications';
import { useInstallPrompt } from '../../../../hooks/useInstallPrompt';
import { isIPhone } from '../../../../utils/iphone';
import { playSound, Sounds, type SoundName } from '../../../../hooks/useSound';
import { showNotification } from '../../../../utils/notifications';
import { logger } from '../../../../utils/logger';
import { useSettingsChrome, useSettingsFooter } from '../../screen';
import { SectionHeading, SectionSkeleton, SettingsGroup } from './parts';

const SOUNDS: Record<NotificationSettingsValues['soundType'], SoundName> = {
  default: Sounds.channelMessage,
  mention: Sounds.mention,
  dm: Sounds.directMessage,
};

const SOUND_OPTIONS = [
  { value: 'default', label: 'Default' },
  { value: 'mention', label: 'Mention' },
  { value: 'dm', label: 'Direct message' },
];

const LEVEL_OPTIONS = [
  { value: 'all', label: 'All messages', description: 'Get notified for every message in channels.' },
  { value: 'mentions', label: 'Only @mentions', description: 'Only get notified when someone mentions you.' },
  { value: 'none', label: 'Nothing', description: 'No channel notifications. You can still choose per channel.' },
];

export const unsavedText = (changes: number): string => `${changes} unsaved ${changes === 1 ? 'change' : 'changes'}`;

export function NotificationsSection(): JSX.Element {
  const form = useNotificationSettingsForm();
  const toasts = useToasts();
  const permission = useNotificationPermission();
  const push = usePushNotifications();
  const { isIOS, isInstalled } = useInstallPrompt();
  const testPush = useTestPush();
  const [saveFailed, setSaveFailed] = useState(false);
  const { values, change: changeValue } = form;
  // The next edit starts over: an earlier "Couldn't save" no longer describes the draft.
  const change = useCallback(
    (...args: Parameters<typeof changeValue>) => {
      setSaveFailed(false);
      changeValue(...args);
    },
    [changeValue],
  );
  // Reset, or a refetch that made the draft clean: nothing is left to fail.
  useEffect(() => {
    if (!form.dirty) setSaveFailed(false);
  }, [form.dirty]);
  const { footerFlagged } = useSettingsChrome();

  const save = async () => {
    setSaveFailed(false);
    try {
      await form.save();
      toasts.show({ id: 'notification-settings', tone: 'positive', message: 'Notification settings saved' });
    } catch (error) {
      logger.error('Failed to update notification settings:', error);
      setSaveFailed(true);
    }
  };

  const footer = useSettingsFooter(
    form.dirty ? (
      <>
        <Text tone={saveFailed || footerFlagged ? 'danger' : 'secondary'}>
          {saveFailed
            ? "Couldn't save. Try again."
            : footerFlagged
              ? 'Careful — you have unsaved changes'
              : unsavedText(form.changes)}
        </Text>
        <Button variant="ghost" onClick={form.reset} disabled={form.saving}>
          Reset
        </Button>
        <Button variant="primary" onClick={() => void save()} loading={form.saving}>
          Save changes
        </Button>
      </>
    ) : null,
  );

  if (form.loading || form.retrying) return <SectionSkeleton title="Notifications" label="Loading notification settings" />;
  if (form.error)
    return (
      <Stack gap="md">
        <SectionHeading title="Notifications" />
        <Alert severity="danger" action={{ label: 'Try again', onClick: form.retry }}>
          Couldn&apos;t load your notification settings.
        </Alert>
      </Stack>
    );

  const showPush = push.isSupported && push.isServerEnabled;
  // Nothing on this device could notify: the switch reads off, whatever is saved for the others.
  const cannotNotify = !permission.isSupported || permission.isDenied || (isIOS && !isInstalled);
  const requestPermission = async () => {
    if ((await permission.requestPermission()) === 'granted') change('desktopEnabled', true);
  };
  const sendTestPush = async () => {
    const result = await testPush.send();
    toasts.show({ id: 'test-push', tone: result.success ? 'positive' : 'danger', message: result.message });
  };

  return (
    <Stack gap="lg">
      <SectionHeading title="Notifications" />
      {isIOS && !isInstalled && (
        <Alert severity="info" title="Add to your Home Screen first">
          {`${isIPhone() ? 'iPhone' : 'iPad'} notifications work only in the installed app. In Safari, tap Share, then Add to Home Screen, and turn them on there.`}
        </Alert>
      )}
      {permission.isSupported && !permission.isEnabled && !(isIOS && !isInstalled) && (
        <Alert
          severity={permission.isDenied ? 'danger' : 'warning'}
          action={
            permission.isDenied ? undefined : { label: 'Allow notifications', onClick: () => void requestPermission() }
          }
        >
          {permission.isDenied
            ? isIOS
              ? "Notifications are off for Semaphore Chat. Turn them on in the Settings app, under Notifications."
              : 'Notifications are blocked in this browser. Allow them in its site settings to get desktop notifications.'
            : isIOS
              ? 'Notifications are not on yet. Allow them to hear about messages and calls.'
              : 'This browser does not show notifications yet. Allow them to get desktop notifications.'}
        </Alert>
      )}
      <SettingsGroup title={isIOS ? 'This device' : 'Desktop'}>
        <Switch
          checked={!cannotNotify && values.desktopEnabled}
          onChange={(checked) => change('desktopEnabled', checked)}
          disabled={cannotNotify}
          label={isIOS ? 'Notifications' : 'Desktop notifications'}
          description="Show notifications for new messages and mentions."
        />
        {showPush && (
          <>
            <Switch
              checked={push.isSubscribed}
              onChange={() => void push.toggle()}
              disabled={push.isLoading || !permission.isEnabled}
              label="Background notifications"
              description="Get notifications on this device even when the app is closed. Saved at once."
            />
            {push.error && <Alert severity="danger">{push.error}</Alert>}
          </>
        )}
        <Switch
          checked={values.dmNotifications}
          onChange={(checked) => change('dmNotifications', checked)}
          label="Direct messages"
          description="Get notified for every direct message."
        />
        {form.hasFriendRequests && (
          <Switch
            checked={values.friendRequestNotifications}
            onChange={(checked) => change('friendRequestNotifications', checked)}
            label="Friend requests"
            description="When someone sends you a friend request."
          />
        )}
      </SettingsGroup>

      <SettingsGroup title="Channels">
        <RadioGroup
          label="Default for channels"
          value={values.defaultChannelLevel}
          onChange={(value) => change('defaultChannelLevel', value as NotificationSettingsValues['defaultChannelLevel'])}
          options={LEVEL_OPTIONS}
        />
      </SettingsGroup>

      <SettingsGroup title="Sounds">
        <Switch
          checked={values.playSound}
          onChange={(checked) => change('playSound', checked)}
          label="Notification sounds"
          description="Play a sound when a notification arrives."
        />
        {values.playSound && (
          <Stack gap="sm" direction="row" wrap>
            <SelectField
              label="Sound"
              value={values.soundType}
              onChange={(value) => change('soundType', value as NotificationSettingsValues['soundType'])}
              options={SOUND_OPTIONS}
            />
            <Button variant="soft" startIcon={<Icon name="Play" size="sm" />} onClick={() => playSound(SOUNDS[values.soundType])}>
              Play
            </Button>
          </Stack>
        )}
      </SettingsGroup>

      <SettingsGroup title="Do Not Disturb">
        <Switch
          checked={values.doNotDisturb}
          onChange={(checked) => change('doNotDisturb', checked)}
          label="Do Not Disturb"
          description="No notifications between these times, in this device's time zone."
        />
        {values.doNotDisturb && (
          <Stack gap="sm" direction="row" wrap>
            <TextField type="time" label="From" value={values.dndStartTime} onChange={(value) => change('dndStartTime', value)} />
            <TextField type="time" label="Until" value={values.dndEndTime} onChange={(value) => change('dndEndTime', value)} />
          </Stack>
        )}
      </SettingsGroup>

      <SettingsGroup title="Test">
        <Stack gap="sm" direction="row" wrap>
          <Button
            variant="soft"
            startIcon={<Icon name="Send" size="sm" />}
            disabled={!permission.isEnabled}
            onClick={() =>
              void showNotification({
                title: 'Test notification',
                body: 'Desktop notifications are working.',
                tag: `test-local-${Date.now()}`,
              })
            }
          >
            Send a test notification
          </Button>
          {push.isSubscribed && (
            <Button variant="soft" startIcon={<Icon name="Send" size="sm" />} loading={testPush.sending} onClick={() => void sendTestPush()}>
              Send a test push
            </Button>
          )}
        </Stack>
      </SettingsGroup>
      {footer}
    </Stack>
  );
}
