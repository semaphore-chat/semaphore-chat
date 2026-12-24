/**
 * "Leave community" (#1226), as the native clients' (#1230) and Discord's "Leave Server": the community menu's item
 * asks first, naming the community, and says the voice call ends too when the user is in one there. The community
 * goes only once the server agrees: then the call (if it is there) ends, a toast says so and the user lands home.
 * The server refuses the owner, whose dialog shows the server's words ("Transfer ownership first, ...").
 *
 * Other tabs and devices hear `memberLeftCommunity` (`socket-hub/handlers/communityHandlers.ts`).
 */
import { startTransition, useCallback, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { useConfirmDestructive, useToasts } from '../../../../kit';
import { useActiveChannelCall } from '../../../../data/callBar';
import { navigateAfterLayers } from '../../../../data/systemBack';
import { useLeaveCommunity } from '../../../../data/communitySettings';
import { serverErrorMessage } from '../../../../utils/serverErrorMessage';
import { forgetLastCommunity, readLastCommunity } from '../../../../utils/lastCommunity';

export const LEAVE_LABEL = 'Leave community';
export const LEAVE_FAILED_TEXT = "Couldn't leave the community. Try again.";

/** Pure: the question's title. */
export const leaveTitle = (name: string): string => `Leave ${name}?`;

/** Pure: what leaving costs; the voice call too when the user is in one in this community. */
export function leaveDescription(inCall: boolean): string {
  const base = "You'll lose access to its channels and messages. To come back, you'll need a new invite.";
  return inCall ? `${base} You'll also leave the voice call.` : base;
}

export interface LeaveCommunityConfirm {
  /** Opens the question (the menu item). Stable. */
  request: () => void;
  /** Render once, outside anything that goes away when the community does. */
  dialog: JSX.Element;
}

/** The question and the leave, for the community `communityId` named `name`. */
export function useLeaveCommunityConfirm(
  communityId: string,
  name: string,
  /** `stay`: asked from outside the community (its dock icon), so leaving does not move the user. */
  { stay = false }: { stay?: boolean } = {},
): LeaveCommunityConfirm {
  const { leave } = useLeaveCommunity(communityId);
  const activeCall = useActiveChannelCall();
  const inCall = activeCall !== null && activeCall.communityId === communityId;
  const toasts = useToasts();
  const navigate = useNavigate();
  const run = useCallback(async () => {
    await leave();
    // The server agreed (and has removed the user from the community's rooms): hang up here too.
    if (activeCall !== null && activeCall.communityId === communityId) activeCall.leave();
  }, [leave, activeCall, communityId]);
  const onDone = useCallback(() => {
    // Home must not lead back to a community the user has left.
    if (readLastCommunity() === communityId) forgetLastCommunity();
    toasts.show({ id: 'community-left', tone: 'positive', message: `Left ${name}` });
    // The closing dialog's history entry goes first (the system Back): a replace now would rewrite it instead.
    if (!stay) navigateAfterLayers(() => startTransition(() => void navigate('/', { replace: true })));
  }, [toasts, name, navigate, communityId, stay]);
  const { request, dialog } = useConfirmDestructive({
    title: leaveTitle(name),
    description: leaveDescription(inCall),
    confirmLabel: LEAVE_LABEL,
    run,
    errorMessage: (error) => serverErrorMessage(error, LEAVE_FAILED_TEXT),
    onDone,
  });
  return { request, dialog };
}
