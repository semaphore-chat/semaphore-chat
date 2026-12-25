/**
 * Makes the app believe it's logged in, without touching AuthGate's actual
 * token-validation state machine (see `AuthenticatedShell.tsx` for why the
 * sandbox renders its own provider stack instead of `<AuthGate/>`).
 */
import { setAccessToken } from '../../utils/tokenService';

/** Idempotent — safe to call on every story render. */
export function configureMockAuth(): void {
  setAccessToken('ladle-mock-access-token');
}
