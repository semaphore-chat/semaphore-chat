/**
 * The banner row (shell/lounge/pieces/ShellBanners.tsx) in AppFrame's `banner` slot:
 * an incoming call, offline, a desktop sign-in, the web app's update, the offer to install it, the offer of the native app, and several at once, which stack most
 * urgent first. The island below stands for the
 * screen the row sits above.
 */
import type { JSX } from 'react';
import { AppFrame, Island, Text } from '../../kit';
import { ShellBanners } from '../../shell/lounge/pieces/ShellBanners';
import { NO_BANNERS, type ShellBannersModel } from '../../shell/lounge/pieces/shellBannersModel';
import type { ModeName } from '../../theme/derive/derivePalette';
import { nativeAppDownload, type NativeAppPlatform } from '../../utils/nativeApps';
import { KitFrameStage } from '../fixtures/kitStory';

const noop = () => undefined;

const incomingCall: ShellBannersModel['incomingCall'] = { callerName: 'pri', groupName: 'pri', onJoin: noop, onDecline: noop };
const signIn: ShellBannersModel['signIn'] = {
  message: "Your account was signed in to on another device. If this wasn't you, sign it out in Settings > Sessions. Then change your password if you can.",
  onDismiss: noop,
};
const webUpdate: ShellBannersModel['webUpdate'] = { onReload: noop };
const install: ShellBannersModel['install'] = { ios: false, onInstall: noop, onDismiss: noop };
const installIos: ShellBannersModel['install'] = { ios: true, onInstall: noop, onDismiss: noop };

function nativeApp(platform: NativeAppPlatform): ShellBannersModel['nativeApp'] {
  const { title, text, otherPackages } = nativeAppDownload(platform);
  return {
    title,
    text,
    onDownload: noop,
    otherPackages: otherPackages && { label: otherPackages.label, onOpen: noop },
    onDismiss: noop,
  };
}

function Row({ mode = 'dark', themeId, model }: { mode?: ModeName; themeId?: string; model: Partial<ShellBannersModel> }): JSX.Element {
  return (
    <KitFrameStage mode={mode} themeId={themeId}>
      <AppFrame banner={<ShellBanners {...NO_BANNERS} {...model} />}>
        <Island as="main" label="Couch Co-op" scroll>
          <Text variant="title" as="h1">
            Couch Co-op
          </Text>
          <Text tone="secondary">The screen below the banner row keeps the rest of the frame.</Text>
        </Island>
      </AppFrame>
    </KitFrameStage>
  );
}

/** A direct-message call ringing: Join and Decline. */
export const Incoming = () => <Row mode="dark" model={{ incomingCall }} />;

/** The ring in a red light, a red dark and a green theme: Join stays green. */
export const IncomingFireTruck = () => <Row themeId="fire-truck" model={{ incomingCall }} />;
export const IncomingCherryCola = () => <Row themeId="cherry-cola" model={{ incomingCall }} />;
export const IncomingPine = () => <Row themeId="pine" model={{ incomingCall }} />;

/** The browser has no network. */
export const Offline = () => <Row mode="dark" model={{ connection: 'offline' }} />;

/** The network is up but the server cannot be reached (after a connection was lost). */
export const Unreachable = () => <Row mode="dark" model={{ connection: 'unreachable' }} />;

/** The first connect is taking longer than a moment. */
export const Connecting = () => <Row mode="dark" model={{ connection: 'connecting' }} />;

/** The server unreachable, light. */
export const ConnectionLight = () => <Row mode="light" model={{ connection: 'unreachable' }} />;

/** The account was signed in to on another device: stays until dismissed. */
export const SignIn = () => <Row mode="dark" model={{ signIn }} />;

/** A sign-in provider was connected to the account. */
export const ProviderLinked = () => (
  <Row
    mode="dark"
    model={{
      signIn: {
        message: "A sign-in provider was connected to your account. If this wasn't you, disconnect it in Settings > Sessions.",
        onDismiss: noop,
      },
    }}
  />
);

/** Two at once: the call above the connection notice. */
export const TwoAtOnce = () => <Row mode="dark" model={{ incomingCall, connection: 'unreachable' }} />;

/** Two at once, light. */
export const TwoAtOnceLight = () => <Row mode="light" model={{ incomingCall, connection: 'unreachable' }} />;

/**
 * More pending than fit (a call, the server unreachable, a desktop sign-in, a web update,
 * the install offer): two show on a phone or tablet, three at wide, by priority; the rest wait.
 */
export const SixPending = () => (
  <Row mode="dark" model={{ incomingCall, connection: 'unreachable', signIn, webUpdate, install }} />
);

/** Six pending, light. */
export const SixPendingLight = () => (
  <Row mode="light" model={{ incomingCall, connection: 'unreachable', signIn, webUpdate, install }} />
);

/** A new web version is waiting (the browser app): Reload. */
export const WebUpdate = () => <Row mode="dark" model={{ webUpdate }} />;

/** The web update, light. */
export const WebUpdateLight = () => <Row mode="light" model={{ webUpdate }} />;

/** Reload was pressed while another tab is in a call: the update waits. */
export const WebUpdateHeld = () => <Row mode="dark" model={{ webUpdate: { onReload: noop, held: true } }} />;

/** The offer to install the app: a quiet note with Install and Dismiss. */
export const Install = () => <Row mode="dark" model={{ install }} />;

/** The install offer on iOS: the manual steps, no Install button. */
export const InstallIos = () => <Row mode="dark" model={{ install: installIos }} />;

/** The install offer, light. */
export const InstallLight = () => <Row mode="light" model={{ install }} />;

/** The offer of the desktop app on Windows, with the unsigned installer's warning. */
export const NativeAppWindows = () => <Row mode="dark" model={{ nativeApp: nativeApp('windows') }} />;

/** On Linux: the AppImage, and the releases page for the packages. */
export const NativeAppLinux = () => <Row mode="dark" model={{ nativeApp: nativeApp('linux') }} />;

/** On Android: the APK. */
export const NativeAppAndroid = () => <Row mode="dark" model={{ nativeApp: nativeApp('android') }} />;

/** Linux, light. */
export const NativeAppLinuxLight = () => <Row mode="light" model={{ nativeApp: nativeApp('linux') }} />;

/** With another banner waiting, the offer does not show. */
export const NativeAppBehindAnother = () => <Row mode="dark" model={{ webUpdate, nativeApp: nativeApp('windows') }} />;

const notifications = (iphone: boolean): ShellBannersModel['notifications'] => ({ iphone, onEnable: noop, onDismiss: noop });

/** The installed app, before notifications were asked for. */
export const Notifications = () => <Row mode="dark" model={{ notifications: notifications(false) }} />;

/** The same on an iPhone, light. */
export const NotificationsIphone = () => <Row mode="light" model={{ notifications: notifications(true) }} />;
