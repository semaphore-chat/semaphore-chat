/**
 * The buttons under a profile (#848 C4, U2), as Discord's: on someone else's, Message and the friend button; on your
 * own, Edit profile. A press that leaves (Message, Edit profile) calls `onLeave` first, so a Sheet closes before the
 * route changes.
 */
import { useCallback, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Button, Icon, Pill, Stack, useToasts } from '../../../../kit';
import { dmConversationPath } from '../../../../data/inbox';
import { useFriendship, useStartConversation, type FriendState } from '../../../../data/profile';
import { userSettingsPath } from '../../screens/settings/sections';

const PROFILE_SETTINGS_PATH = userSettingsPath('profile');

const FRIEND_FAILED: Record<FriendState, string> = {
  none: "Couldn't send the friend request. Try again.",
  sent: "Couldn't cancel the friend request. Try again.",
  received: "Couldn't accept the friend request. Try again.",
  friends: '',
  unavailable: '',
};

function FriendButton({ userId }: { userId: string }): JSX.Element | null {
  const friendship = useFriendship(userId, true);
  const toasts = useToasts();
  const { state, act } = friendship;
  const press = useCallback(() => {
    act().catch(() => toasts.show({ id: 'profile-friend', tone: 'danger', message: FRIEND_FAILED[state] }));
  }, [act, state, toasts]);
  switch (state) {
    case 'none':
      return (
        <Button variant="soft" startIcon={<Icon name="UserPlus" size="sm" />} loading={friendship.busy} onClick={press}>
          Add friend
        </Button>
      );
    case 'received':
      return (
        <Button variant="soft" startIcon={<Icon name="Check" size="sm" />} loading={friendship.busy} onClick={press}>
          Accept friend request
        </Button>
      );
    case 'sent':
      return (
        <Button variant="ghost" loading={friendship.busy} onClick={press}>
          Cancel friend request
        </Button>
      );
    case 'friends':
      return (
        <Pill tone="positive" icon="Check">
          Friends
        </Pill>
      );
    case 'unavailable':
      return null;
  }
}

export interface ProfileActionsProps {
  userId: string;
  own: boolean;
  /** Leave out Message: the 1:1 conversation with them is already open. */
  inConversation?: boolean;
  /** Called before a press navigates away (the Sheet closes). */
  onLeave?: () => void;
}

export function ProfileActions({ userId, own, inConversation = false, onLeave }: ProfileActionsProps): JSX.Element {
  const navigate = useNavigate();
  const toasts = useToasts();
  const { start, starting } = useStartConversation();
  const message = useCallback(() => {
    start(userId).then(
      (id) => {
        onLeave?.();
        void navigate(dmConversationPath(id));
      },
      () => toasts.show({ id: 'profile-message', tone: 'danger', message: "Couldn't open the conversation. Try again." }),
    );
  }, [start, userId, onLeave, navigate, toasts]);
  if (own)
    return (
      <Stack direction="row" gap="sm" wrap>
        <Button
          variant="soft"
          startIcon={<Icon name="Pencil" size="sm" />}
          onClick={() => {
            onLeave?.();
            void navigate(PROFILE_SETTINGS_PATH);
          }}
        >
          Edit profile
        </Button>
      </Stack>
    );
  return (
    <Stack direction="row" gap="sm" wrap>
      {!inConversation && (
        <Button variant="primary" startIcon={<Icon name="MessageSquare" size="sm" />} loading={starting} onClick={message}>
          Message
        </Button>
      )}
      <FriendButton userId={userId} />
    </Stack>
  );
}
