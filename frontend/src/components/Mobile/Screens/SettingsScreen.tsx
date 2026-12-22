import React, { lazy, Suspense } from 'react';
import { AppLoadingFallback } from '../../AppErrorFallback';

/** On demand, as the desktop route loads it (routes.tsx): the page is large, and the first load has a size budget. */
const SettingsPage = lazy(() => import('../../../pages/SettingsPage'));

/** The settings page under the phone and tablet layouts' own "Settings" bar. */
export const SettingsScreen: React.FC = () => (
  <Suspense fallback={<AppLoadingFallback />}>
    <SettingsPage />
  </Suspense>
);
