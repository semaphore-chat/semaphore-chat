import type { QueryClient } from "@tanstack/react-query";
import { disconnectSocket } from "./socketSingleton";
import { clearComposerDrafts } from "../hooks/useComposerDraft";
import { clearShellSessionState } from "../shell/sessionState";
import { clearSessionCaches } from "./clearSessionCaches";

/**
 * Another account took over the session this tab was using (see
 * tokenService onAccountChanged): drop what belongs to the previous one and
 * load the page again as the new one. Not endLocalSession(): the session
 * itself is valid and belongs to the new account, so its tokens stay.
 */
export function reloadForNewAccount(queryClient: QueryClient): void {
  disconnectSocket();
  clearComposerDrafts();
  clearShellSessionState(queryClient);
  clearSessionCaches(queryClient);
  window.location.reload();
}
