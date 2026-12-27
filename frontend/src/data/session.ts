/**
 * Signing out: the app's one sign-out sequence (`hooks/useLogout` over
 * `utils/signOutSession`, the shared teardown): leave a call, end the session on the server (with a
 * timeout), always clear everything local, then go to the login page. Nothing here tears anything down
 * of its own.
 */
import { useLogout } from '../hooks/useLogout';
import type { BeforeServerLogout } from '../utils/signOutSession';

export type { BeforeServerLogout };

export interface SignOut {
  /** Runs the sign-out. While one runs, a second call returns the running one. Resolves after navigating. */
  signOut(beforeServerLogout?: BeforeServerLogout): Promise<void>;
}

export function useSignOut(): SignOut {
  // The busy state is the sign-out question's (its confirm button), owned by the frame across widths.
  const { handleLogout } = useLogout();
  return { signOut: (beforeServerLogout) => (beforeServerLogout ? handleLogout(undefined, beforeServerLogout) : handleLogout()) };
}
