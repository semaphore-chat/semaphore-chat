import React, { lazy, Suspense } from 'react';
import { useElectronAPI } from '../../contexts/ElectronContext';
import { useNativeMoveEntry } from '../../data/nativeMove';
import { useNativeAppPlatform } from '../../hooks/useNativeAppPlatform';

const NativeAppSettingsCard = lazy(() => import('./NativeAppSettingsCard'));
const NativeMoveClassic = lazy(() => import('../Electron/NativeMoveClassic'));

const Frame: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <div id="settings-app" style={{ scrollMarginTop: 24, marginBottom: 24 }}>
    <Suspense fallback={null}>{children}</Suspense>
  </div>
);

const DesktopMoveSettings: React.FC = () => {
  const move = useNativeMoveEntry();
  if (!move) return null;
  return (
    <Frame>
      <NativeMoveClassic kind="card" moved={move.moved} onOpen={move.open} />
    </Frame>
  );
};

/** The settings page's permanent way to the native app: the download for this device, or the desktop app's move. */
const NativeAppSettings: React.FC = () => {
  const platform = useNativeAppPlatform();
  const electron = useElectronAPI() !== null;
  if (electron) return <DesktopMoveSettings />;
  if (!platform) return null;

  return (
    <Frame>
      <NativeAppSettingsCard platform={platform} />
    </Frame>
  );
};

export default NativeAppSettings;
