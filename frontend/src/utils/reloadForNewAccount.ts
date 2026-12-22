import type { QueryClient } from "@tanstack/react-query";
import { disconnectSocket } from "./socketSingleton";
import { clearComposerDrafts } from "../hooks/useComposerDraft";
import { clearShellSessionState } from "../shell/sessionState";
import { clearSessionCaches } from "./clearSessionCaches";
import { closeShownNotifications } from "./pushSession";
import { closeRaisedFriendRequestAlerts } from "./friendRequestAlerts";

/**
 * Another account took over the session this tab was using (see
 * tokenService onAccountChanged): drop what belongs to the previous one and
 * load the page again as the new one. Not endLocalSession(): the session
 * itself is valid and belongs to the new account, so its tokens stay. It starts
 * at home: the previous account's page may not be theirs (an invite link stays).
 */
export function reloadForNewAccount(queryClient: QueryClient, previousUserId: string): void {
  disconnectSocket();
  clearComposerDrafts();
  clearShellSessionState(queryClient);
  clearSessionCaches(queryClient);
  // Without a navigation event: nothing renders between here and the reload
  if (!window.location.hash.startsWith("#/join/")) window.history.replaceState(null, "", "#/");
  // This tab's own alerts are the previous account's, whoever the push subscription belongs to by now
  void Promise.all([closeRaisedFriendRequestAlerts(), closeShownNotifications(previousUserId)]).then(() =>
    window.location.reload(),
  );
}
