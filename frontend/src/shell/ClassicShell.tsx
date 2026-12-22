import React, { lazy, Suspense } from 'react';
import { MobileLayout } from '../components/Mobile/MobileLayout';
import { TabletLayout } from '../components/Mobile/Tablet/TabletLayout';
import { DesktopLayout } from '../components/Desktop/DesktopLayout';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { NewDesignBanner } from '../components/PWA/NewDesignBanner';
import { useResponsive } from '../hooks/useResponsive';
import type { User } from '../types/auth.type';

/** After the page: it is an offer, and the first load has a size budget. */
const NativeAppNudge = lazy(() =>
  import('../components/PWA/NativeAppNudge').then((module) => ({ default: module.NativeAppNudge })),
);

interface ClassicShellProps {
  userData: User | undefined;
}

/** The old shell: the phone, tablet or desktop layout, picked by the old breakpoints. */
export const ClassicShell: React.FC<ClassicShellProps> = ({ userData }) => {
  const { isMobile, isTablet } = useResponsive();
  return (
    <>
      {isMobile ? <MobileLayout /> : isTablet ? <TabletLayout /> : <DesktopLayout userData={userData} />}
      {/* Non-essential: a crash here just drops the offer. */}
      <ErrorBoundary fallback={() => null}>
        <NewDesignBanner />
      </ErrorBoundary>
      <ErrorBoundary fallback={() => null}>
        <Suspense fallback={null}>
          <NativeAppNudge />
        </Suspense>
      </ErrorBoundary>
    </>
  );
};
