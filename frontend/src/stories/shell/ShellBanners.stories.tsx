/**
 * The new shell's banner row (shell/lounge/pieces/ShellBanners.tsx) in AppFrame's `banner` slot:
 * an incoming call, offline, a desktop sign-in, the desktop app's update (downloading, ready,
 * failed), the web app's update, the offer to install it, the offer of the native app, and several at once, which stack most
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
  message: "A desktop app just signed in to your account. If this wasn't you, change your password.",
  onDismiss: noop,
};
const downloading: ShellBannersModel['update'] = { state: 'downloading', progress: 42 };
const ready: ShellBannersModel['update'] = { state: 'ready', version: '0.11.0', onRestart: noop };
const failed: ShellBannersModel['update'] = { state: 'error', onDismiss: noop };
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

function Row({ mode, model }: { mode: ModeName; model: Partial<ShellBannersModel> }): JSX.Element {
  return (
    <KitFrameStage mode={mode}>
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

/** The browser has no network. */
export const Offline = () => <Row mode="dark" model={{ connection: 'offline' }} />;

/** The network is up but the server cannot be reached (after a connection was lost). */
export const Unreachable = () => <Row mode="dark" model={{ connection: 'unreachable' }} />;

/** The first connect is taking longer than a moment. */
export const Connecting = () => <Row mode="dark" model={{ connection: 'connecting' }} />;

/** The server unreachable, light. */
export const ConnectionLight = () => <Row mode="light" model={{ connection: 'unreachable' }} />;

/** A desktop app signed in to the account: stays until dismissed. */
export const SignIn = () => <Row mode="dark" model={{ signIn }} />;

/** The desktop app's update downloading (a quiet note). */
export const UpdateDownloading = () => <Row mode="dark" model={{ update: downloading }} />;

/** The update downloaded: Restart now. */
export const UpdateReady = () => <Row mode="dark" model={{ update: ready }} />;

/** The download failed. */
export const UpdateError = () => <Row mode="dark" model={{ update: failed }} />;

/** Two at once: the call above the connection notice. */
export const TwoAtOnce = () => <Row mode="dark" model={{ incomingCall, connection: 'unreachable' }} />;

/** Two at once, light. */
export const TwoAtOnceLight = () => <Row mode="light" model={{ incomingCall, connection: 'unreachable' }} />;

/**
 * Six pending at once (a call, the server unreachable, a desktop sign-in, an update ready, a web update,
 * the install offer): two show on a phone or tablet, three at wide, by priority; the rest wait.
 */
export const SixPending = () => (
  <Row mode="dark" model={{ incomingCall, connection: 'unreachable', signIn, update: ready, webUpdate, install }} />
);

/** Six pending, light. */
export const SixPendingLight = () => (
  <Row mode="light" model={{ incomingCall, connection: 'unreachable', signIn, update: ready, webUpdate, install }} />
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

/** The update downloading, light. */
export const UpdateDownloadingLight = () => <Row mode="light" model={{ update: downloading }} />;

/** The download failed, light. */
export const UpdateErrorLight = () => <Row mode="light" model={{ update: failed }} />;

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
