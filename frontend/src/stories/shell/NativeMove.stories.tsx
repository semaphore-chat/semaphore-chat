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
const WIDE = { viewports: ['tablet', 'desktop'] };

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
      <NativeMoveDialog package={pkg} moved={done} open onClose={noop} onDownload={noop} />
    </KitProvider>
  );
}

export const BannerOffer = () => <Banner mode="dark" notice={offer} />;
BannerOffer.meta = WIDE;
export const BannerOfferLight = () => <Banner mode="light" notice={offer} />;
BannerOfferLight.meta = WIDE;
export const BannerMoved = () => <Banner mode="dark" notice={moved} />;
BannerMoved.meta = WIDE;
export const BannerMovedLight = () => <Banner mode="light" notice={moved} />;
BannerMovedLight.meta = WIDE;

/** The classic shell's banner and settings card (its own appearance setting decides the mode). */
export const ClassicOffer = () => <NativeMoveClassic kind="offer" notice={offer} />;
ClassicOffer.meta = WIDE;
export const ClassicMoved = () => <NativeMoveClassic kind="offer" notice={moved} />;
ClassicMoved.meta = WIDE;
export const ClassicSettingsCard = () => <NativeMoveClassic kind="card" moved={false} onOpen={noop} />;
ClassicSettingsCard.meta = WIDE;

export const DialogAppImage = () => <Dialog mode="dark" pkg="appimage" />;
DialogAppImage.meta = WIDE;
export const DialogDeb = () => <Dialog mode="dark" pkg="deb" />;
DialogDeb.meta = WIDE;
export const DialogDebLight = () => <Dialog mode="light" pkg="deb" />;
DialogDebLight.meta = WIDE;
export const DialogRpm = () => <Dialog mode="dark" pkg="rpm" />;
DialogRpm.meta = WIDE;
export const DialogWindows = () => <Dialog mode="dark" pkg="windows" />;
DialogWindows.meta = WIDE;
export const DialogMoved = () => <Dialog mode="dark" pkg="appimage" done />;
DialogMoved.meta = WIDE;
export const DialogMovedLight = () => <Dialog mode="light" pkg="deb" done />;
DialogMovedLight.meta = WIDE;
