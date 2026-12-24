import { useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { Box, Typography, Button, CircularProgress } from '@mui/material';
import { Error as ErrorIcon } from '@mui/icons-material';
import { CALL_RELOAD_WARNING } from '../utils/callReloadWarning';
import { applyUpdate, isUpdateHeld, shouldShowUpdate, subscribeSwUpdate, UPDATE_HELD_TEXT } from '../utils/swUpdate';

interface AppErrorFallbackProps {
  error?: Error;
}

/** Reloads, through the waiting web update if there is one; false when another tab holds it back. */
async function reloadThroughUpdate(): Promise<boolean> {
  // Not while this tab is busy: the new worker would then wait to reload it, and the press would do nothing.
  if (shouldShowUpdate()) {
    try {
      return (await applyUpdate()) === 'applied';
    } catch {
      // No worker to hand over to: a plain reload.
    }
  }
  window.location.reload();
  return true;
}

/**
 * Full-page fallback for the app-level ErrorBoundary in App.tsx.
 *
 * This is the outermost safety net — it only renders when a render error
 * escaped every closer boundary (e.g. RouteErrorBoundary), which means we
 * can't be confident about the state of anything below it (auth, sockets,
 * voice connection, etc). Recovery is a full reload rather than an in-place
 * reset; it takes a waiting web update, as `LoadFailedScreen`'s reloads do.
 */
export const AppErrorFallback: React.FC<AppErrorFallbackProps> = ({ error }) => {
  const held = useSyncExternalStore(subscribeSwUpdate, isUpdateHeld);
  return (
    <Box
      sx={{
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'center',
        justifyContent: 'center',
        minHeight: 'var(--full-dvh, 100vh)',
        width: '100%',
        p: 3,
        textAlign: 'center',
        bgcolor: 'background.canvas',
      }}
    >
      <ErrorIcon sx={{ fontSize: 'icon.6xl', color: 'error.main', mb: 2 }} />
      <Typography variant="h5" gutterBottom color="text.primary">
        Something went wrong
      </Typography>
      <Typography variant="body2" color="text.secondary" sx={{ mb: 3, maxWidth: 480 }}>
        {error?.message || 'An unexpected error occurred and the app needs to reload.'}
        {held ? ` ${UPDATE_HELD_TEXT}` : ''}
      </Typography>
      <Button
        variant="contained"
        color="primary"
        onClick={() => void reloadThroughUpdate()}
      >
        Reload
      </Button>
    </Box>
  );
};

/**
 * The centred spinner shown while a lazy part of the app loads: App's top-level
 * Suspense, and the shell's or a sign-in
 * screen's while its chunk loads.
 */
export const AppLoadingFallback: React.FC = () => (
  <Box sx={{ display: 'flex', justifyContent: 'center', alignItems: 'center', minHeight: 'var(--full-dvh)' }}>
    <CircularProgress />
  </Box>
);

interface LoadFailedScreenProps {
  /** Loads the chunk that failed (or whose screen crashed) once more. */
  load: () => Promise<unknown>;
  /** The chunk is here: render what needs it again. */
  onLoaded: () => void;
  /** A call runs underneath: Retry then never reloads the page by itself, since that would end it. */
  inCall?: boolean;
}

/**
 * Shown when the app's shell or a sign-in screen crashed or its chunk did not load (a deploy replaced it, or the
 * network dropped). There is nothing else to fall back to, so this uses only what the first page load already has.
 *
 * A browser can keep a failed dynamic import for the life of the page, so a Retry whose import fails again reloads
 * the page, unless a call would end or the browser is offline (the reload would leave it with no page at all).
 *
 * Either reload takes a waiting web update: the banner row that offers it is gone with the shell, and a plain
 * reload would serve the same precached version again.
 */
export const LoadFailedScreen: React.FC<LoadFailedScreenProps> = ({ load, onLoaded, inCall = false }) => {
  const [retry, setRetry] = useState<'idle' | 'trying' | 'failed'>('idle');
  // Read when the load fails, not when Retry was pressed: a call can start in between.
  const inCallRef = useRef(inCall);
  useLayoutEffect(() => {
    inCallRef.current = inCall;
  }, [inCall]);
  const held = useSyncExternalStore(subscribeSwUpdate, isUpdateHeld);
  const tryAgain = async () => {
    setRetry('trying');
    try {
      await load();
    } catch {
      // Stays 'trying' while the page reloads.
      if (inCallRef.current || !navigator.onLine || !(await reloadThroughUpdate())) setRetry('failed');
      return;
    }
    setRetry('idle');
    onLoaded();
  };
  return (
    <Box
      role="alert"
      sx={{
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'center',
        justifyContent: 'center',
        minHeight: 'var(--full-dvh, 100vh)',
        width: '100%',
        p: 3,
        textAlign: 'center',
        bgcolor: 'background.canvas',
      }}
    >
      <ErrorIcon sx={{ fontSize: 'icon.6xl', color: 'error.main', mb: 2 }} />
      <Typography variant="h5" component="h1" gutterBottom color="text.primary">
        Semaphore Chat could not load
      </Typography>
      <Typography variant="body2" color="text.secondary" sx={{ mb: 3, maxWidth: 480 }}>
        {retry === 'failed' ? 'It still could not load. ' : ''}
        Check your connection, then try again.
        {inCall ? ` ${CALL_RELOAD_WARNING}` : ''}
        {held ? ` ${UPDATE_HELD_TEXT}` : ''}
      </Typography>
      <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap', justifyContent: 'center' }}>
        <Button variant="contained" color="primary" disabled={retry === 'trying'} onClick={() => void tryAgain()}>
          Retry
        </Button>
        <Button variant="outlined" onClick={() => void reloadThroughUpdate()}>
          Reload
        </Button>
      </Box>
    </Box>
  );
};

export default AppErrorFallback;
