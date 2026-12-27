/**
 * The auth screens (epic #848, C4 X1). Each loads lazily; a failed chunk or a crash shows a plain screen with
 * Retry and Reload, so nobody is locked out of signing in.
 */
import { Suspense, type ReactElement } from 'react';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { AppLoadingFallback, LoadFailedScreen } from '../components/AppErrorFallback';
import { logger } from '../utils/logger';
import { loadLoungeAuth } from './loungeAuthChunk';
import { currentLoungeAuth, renewLoungeAuth } from './loungeAuthLazy';

/** The auth screens the Lounge has. Others extend this union as their screens are built. */
export type AuthScreenId =
  | 'login'
  | 'register'
  | 'joinInvite'
  | 'forgotPassword'
  | 'resetPassword'
  | 'onboarding'
  | 'desktopLogin'
  | 'oidc'
  | 'link';

export interface AuthRouteProps {
  screen: AuthScreenId;
}

/** Reads the current lazy component on each mount: after a failure the boundary remounts this with a fresh one. */
function AuthScreen({ screen }: AuthRouteProps): ReactElement {
  const LoungeAuth = currentLoungeAuth();
  return <LoungeAuth screen={screen} />;
}

export function AuthRoute({ screen }: AuthRouteProps): ReactElement {
  return (
    <ErrorBoundary
      onError={() => {
        // React.lazy keeps a failed load for good: the next attempt gets a fresh one.
        renewLoungeAuth();
        logger.warn('The auth screen failed to load.');
      }}
      fallback={(_error, reset) => <LoadFailedScreen load={loadLoungeAuth} onLoaded={reset} />}
    >
      <Suspense fallback={<AppLoadingFallback />}>
        <AuthScreen screen={screen} />
      </Suspense>
    </ErrorBoundary>
  );
}
