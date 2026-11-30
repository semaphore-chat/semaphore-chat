import { lazy } from 'react';
import { loadLoungeAuth } from './loungeAuthChunk';

/**
 * The Lounge's sign-in screen as a lazy component. `React.lazy` remembers a failed load for good, so
 * after a failure (or a crash) `renewLoungeAuth()` hands out a fresh one and the next attempt loads again.
 */
let loungeAuth = lazy(loadLoungeAuth);

export function currentLoungeAuth(): typeof loungeAuth {
  return loungeAuth;
}

export function renewLoungeAuth(): typeof loungeAuth {
  loungeAuth = lazy(loadLoungeAuth);
  return loungeAuth;
}
