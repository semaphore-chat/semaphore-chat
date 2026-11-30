/**
 * The auth screens behind the Lounge's design (epic #848, C4 X1). With the design off, or in the
 * desktop app, the classic page shows unchanged and none of the Lounge's auth chunk is requested.
 * With it on, the screen loads lazily; a failed chunk or a crash falls back to the classic page so
 * nobody is locked out of signing in.
 */
import { Suspense, type ReactElement } from 'react';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { AppLoadingFallback } from '../components/AppErrorFallback';
import { logger } from '../utils/logger';
import { useAuthDesignEnabled } from './authDesign';
import { currentLoungeAuth, renewLoungeAuth } from './loungeAuthLazy';

/** The auth screens the Lounge has. Others extend this union as their screens are built. */
export type AuthScreenId =
  | 'login'
  | 'register'
  | 'joinInvite'
  | 'forgotPassword'
  | 'resetPassword'
  | 'onboarding'
  | 'desktopLogin';

export interface AuthRouteProps {
  screen: AuthScreenId;
  /** The classic page: shown when the design is off, and the fallback whenever the Lounge's fails. */
  classic: ReactElement;
}

export function AuthRoute({ screen, classic }: AuthRouteProps): ReactElement {
  const enabled = useAuthDesignEnabled();
  if (!enabled) {
    return classic;
  }
  const LoungeAuth = currentLoungeAuth();
  return (
    <ErrorBoundary
      onError={() => {
        // React.lazy keeps a failed load for good: the next entry gets a fresh one.
        renewLoungeAuth();
        logger.warn('The Lounge auth screen failed to load; showing the classic screen.');
      }}
      fallback={classic}
    >
      <Suspense fallback={<AppLoadingFallback />}>
        <LoungeAuth screen={screen} />
      </Suspense>
    </ErrorBoundary>
  );
}
