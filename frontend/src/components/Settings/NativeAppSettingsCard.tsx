import type { JSX } from 'react';
import { nativeAppDownload, type NativeAppPlatform } from '../../utils/nativeApps';
import NativeAppCard from '../PWA/NativeAppCard';

/** The settings page's card, loaded with its links and texts when the page shows it. */
export default function NativeAppSettingsCard({ platform }: { platform: NativeAppPlatform }): JSX.Element {
  return <NativeAppCard download={nativeAppDownload(platform)} />;
}
