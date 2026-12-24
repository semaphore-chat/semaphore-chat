/**
 * The desktop app's move to the native app: the banner in the new shell's row and in the classic shell, the dialog
 * for each way the app can be installed, and the finished state once the new app has signed in. Desktop widths
 * only (the desktop window is at least 800px).
 */
import type { JSX } from 'react';
import { AppFrame, Island, KitProvider, Text } from '../../kit';
import { NATIVE_MOVE_TEXT, NATIVE_MOVED_TEXT, type NativeMoveNotice } from '../../data/nativeMove';
import NativeMoveClassic from '../../components/Electron/NativeMoveClassic';
import NativeMoveDialog from '../../shell/lounge/pieces/NativeMoveDialog';
import { ShellBanners } from '../../shell/lounge/pieces/ShellBanners';
import { NO_BANNERS } from '../../shell/lounge/pieces/shellBannersModel';
import type { ModeName } from '../../theme/derive/derivePalette';
import type { NativePackage } from '../../types/electron-api';
import { KitFrameStage } from '../fixtures/kitStory';

const noop = () => undefined;
const WINDOWS_UNINSTALLER =
  'C:\\Users\\alexandra\\AppData\\Local\\Programs\\Semaphore Chat\\Uninstall Semaphore Chat.exe';

const offer: NativeMoveNotice = {
  moved: false,
  text: NATIVE_MOVE_TEXT,
  actionLabel: 'Get the new app',
  onAction: noop,
  onLater: noop,
};
const moved: NativeMoveNotice = { ...offer, moved: true, text: NATIVE_MOVED_TEXT, actionLabel: 'How to remove it' };

function Banner({ mode, notice }: { mode: ModeName; notice: NativeMoveNotice }): JSX.Element {
  return (
    <KitFrameStage mode={mode}>
      <AppFrame banner={<ShellBanners {...NO_BANNERS} nativeMove={notice} />}>
        <Island as="main" label="Couch Co-op" scroll>
          <Text variant="title" as="h1">
            Couch Co-op
          </Text>
        </Island>
      </AppFrame>
    </KitFrameStage>
  );
}

function Dialog({ mode, pkg, done = false }: { mode: ModeName; pkg: NativePackage; done?: boolean }): JSX.Element {
  return (
    <KitProvider base="#8E75FF" mode={mode} intensity="minimal">
      <NativeMoveDialog
        package={pkg}
        moved={done}
        uninstaller={pkg === 'windows' ? WINDOWS_UNINSTALLER : undefined}
        open
        onClose={noop}
        onDownload={noop}
      />
    </KitProvider>
  );
}

export const BannerOffer = () => <Banner mode="dark" notice={offer} />;
BannerOffer.meta = { viewports: ['tablet', 'desktop'] };
export const BannerOfferLight = () => <Banner mode="light" notice={offer} />;
BannerOfferLight.meta = { viewports: ['tablet', 'desktop'] };
export const BannerMoved = () => <Banner mode="dark" notice={moved} />;
BannerMoved.meta = { viewports: ['tablet', 'desktop'] };
export const BannerMovedLight = () => <Banner mode="light" notice={moved} />;
BannerMovedLight.meta = { viewports: ['tablet', 'desktop'] };

/** The classic shell's banner and settings card (its own appearance setting decides the mode). */
export const ClassicOffer = () => <NativeMoveClassic kind="offer" notice={offer} />;
ClassicOffer.meta = { viewports: ['tablet', 'desktop'] };
export const ClassicMoved = () => <NativeMoveClassic kind="offer" notice={moved} />;
ClassicMoved.meta = { viewports: ['tablet', 'desktop'] };
export const ClassicSettingsCard = () => <NativeMoveClassic kind="card" moved={false} onOpen={noop} />;
ClassicSettingsCard.meta = { viewports: ['tablet', 'desktop'] };

export const DialogAppImage = () => <Dialog mode="dark" pkg="appimage" />;
DialogAppImage.meta = { viewports: ['tablet', 'desktop'] };
export const DialogDeb = () => <Dialog mode="dark" pkg="deb" />;
DialogDeb.meta = { viewports: ['tablet', 'desktop'] };
export const DialogDebLight = () => <Dialog mode="light" pkg="deb" />;
DialogDebLight.meta = { viewports: ['tablet', 'desktop'] };
export const DialogRpm = () => <Dialog mode="dark" pkg="rpm" />;
DialogRpm.meta = { viewports: ['tablet', 'desktop'] };
export const DialogWindows = () => <Dialog mode="dark" pkg="windows" />;
DialogWindows.meta = { viewports: ['tablet', 'desktop'] };
export const DialogWindowsLight = () => <Dialog mode="light" pkg="windows" />;
DialogWindowsLight.meta = { viewports: ['tablet', 'desktop'] };
export const DialogMovedWindows = () => <Dialog mode="dark" pkg="windows" done />;
DialogMovedWindows.meta = { viewports: ['tablet', 'desktop'] };
export const DialogMoved = () => <Dialog mode="dark" pkg="appimage" done />;
DialogMoved.meta = { viewports: ['tablet', 'desktop'] };
export const DialogMovedLight = () => <Dialog mode="light" pkg="deb" done />;
DialogMovedLight.meta = { viewports: ['tablet', 'desktop'] };
