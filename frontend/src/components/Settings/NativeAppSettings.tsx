import React, { lazy, Suspense } from 'react';
import { useNativeAppPlatform } from '../../hooks/useNativeAppPlatform';

const NativeAppSettingsCard = lazy(() => import('./NativeAppSettingsCard'));

/** The settings page's permanent download of the native app for this device. */
const NativeAppSettings: React.FC = () => {
  const platform = useNativeAppPlatform();
  if (!platform) return null;

  return (
    <div id="settings-app" style={{ scrollMarginTop: 24, marginBottom: 24 }}>
      <Suspense fallback={null}>
        <NativeAppSettingsCard platform={platform} />
      </Suspense>
    </div>
  );
};

export default NativeAppSettings;
