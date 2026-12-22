import React, { lazy, Suspense } from 'react';
import { useNativeAppDownload } from '../../data/nativeAppNudge';

const NativeAppCard = lazy(() => import('../PWA/NativeAppCard'));

/** The settings page's permanent download of the native app for this device. */
const NativeAppSettings: React.FC = () => {
  const download = useNativeAppDownload();
  if (!download) return null;

  return (
    <div id="settings-app" style={{ scrollMarginTop: 24, marginBottom: 24 }}>
      <Suspense fallback={null}>
        <NativeAppCard download={download} />
      </Suspense>
    </div>
  );
};

export default NativeAppSettings;
