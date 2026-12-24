/**
 * The user's own card at the foot of the left island (design §3.3; compact and wide only, a phone has
 * none): avatar with presence, name, a line ("In Squad Up" in a call, else the status text), and in a
 * call the mic and deafen STATE as status (an icon and words, no buttons: the call controls live on the
 * call bar at every width). The state comes from the call bar model, the one model both shells read, so
 * push-to-talk, server mute and a missing SPEAK permission read as they do on the classic bar.
 * The account menu at its end (a "more" button): Settings, Keyboard shortcuts (the shortcut sheet), Your profile
 * (your profile Sheet), and Sign out…, asked first (the frame's sign-out question, `../signOutConfirm`).
 */
import { startTransition, useCallback, useContext, useRef, useState, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Avatar, Card, Icon, IconButton, Menu, Skeleton, Stack, Text, personColour, type MenuEntry } from '../../../../kit';
import { useSignOutRequest } from '../signOutRequest';
import { ShortcutSheet } from '../../frame/LoungeShortcuts';
import { useCallBarModel } from '../../../../data/callBar';
import { callFromModel, callState } from './lines';
import { useConnectionState } from '../../../../data/connection';
import { hasInstanceAdmin, useInstanceAdminAccess } from '../../../../data/instanceAdmin';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { UserProfileContext } from '../../../../contexts/UserProfileContext';
import { presenceOf, useUserPresence } from '../../../../data/presence';

/** Your mic in the call, as status. */
export type UserCardMic = 'on' | 'muted' | 'serverMuted' | 'blocked' | 'pushToTalk';

export interface UserCardCall {
  mic: UserCardMic;
  deafened: boolean;
  /** The push-to-talk key ("V"), when `mic` is `pushToTalk`. */
  keyLabel?: string | null;
}

export interface UserCardProps {
  /** Null while your profile loads. */
  name: string | null;
  src?: string;
  /** Your avatar colour (`personColour(your id)`); none gives the neutral fill. */
  colour?: string;
  online: boolean;
  /** Online but idle (away dot, "Idle"); ignored while offline. */
  idle?: boolean;
  /** "In Squad Up", or your status text; null for none. */
  line: string | null;
  /** In a call: how your mic and sound are. Null out of a call. */
  call: UserCardCall | null;
  onSettings(): void;
  onProfile(): void;
  /** Sign out… : the connected card opens the confirmation. */
  onSignOut(): void;
  /** Present only for an admin: the entry to `/admin`. */
  onInstanceAdmin?: () => void;
  /** The entry that opens the shortcut sheet. */
  onShortcuts?: () => void;
}

export const ACCOUNT_MENU_LABEL = 'Account menu';

type AccountMenuProps = Pick<UserCardProps, 'onSettings' | 'onProfile' | 'onSignOut' | 'onInstanceAdmin' | 'onShortcuts'>;

/** The card's one button: a menu of the account's places and Sign out…. */
function AccountMenu({ onSettings, onProfile, onSignOut, onInstanceAdmin, onShortcuts }: AccountMenuProps): JSX.Element {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const choose = (action: () => void) => () => {
    setOpen(false);
    action();
  };
  const adminItems: MenuEntry[] =
    onInstanceAdmin === undefined
      ? []
      : [{ id: 'instance-admin', label: 'Instance admin', icon: 'Shield', onSelect: choose(onInstanceAdmin) }];
  const shortcutItems: MenuEntry[] =
    onShortcuts === undefined
      ? []
      : [{ id: 'shortcuts', label: 'Keyboard shortcuts', icon: 'Keyboard', onSelect: choose(onShortcuts) }];
  const items: MenuEntry[] = [
    { id: 'settings', label: 'Settings', icon: 'Settings', onSelect: choose(onSettings) },
    ...adminItems,
    ...shortcutItems,
    { id: 'profile', label: 'Your profile', icon: 'User', onSelect: choose(onProfile) },
    { id: 'sign-out', label: 'Sign out…', icon: 'LogOut', tone: 'danger', onSelect: choose(onSignOut) },
  ];
  return (
    <>
      <IconButton
        ref={button}
        icon="Ellipsis"
        label={ACCOUNT_MENU_LABEL}
        size="sm"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((was) => !was)}
      />
      <Menu
        open={open}
        anchor={button.current}
        onClose={() => setOpen(false)}
        label={ACCOUNT_MENU_LABEL}
        items={items}
        placement="top-end"
      />
    </>
  );
}

export function UserCard({
  name,
  src,
  colour,
  online,
  idle = false,
  line,
  call,
  onSettings,
  onProfile,
  onSignOut,
  onInstanceAdmin,
  onShortcuts,
}: UserCardProps): JSX.Element {
  const state = call ? callState(call) : null;
  const menu = (
    <AccountMenu
      onSettings={onSettings}
      onProfile={onProfile}
      onSignOut={onSignOut}
      onInstanceAdmin={onInstanceAdmin}
      onShortcuts={onShortcuts}
    />
  );
  if (name === null) {
    return (
      <Card padding="md">
        <Stack direction="row" gap="sm">
          <Skeleton shape="circle" size="md" />
          <Stack gap="xs" fill>
            <Skeleton shape="text" lines={2} />
          </Stack>
          {menu}
        </Stack>
      </Card>
    );
  }
  const shownName = name;
  return (
    <Card padding="md">
      <Stack direction="row" gap="sm">
        <Avatar name={shownName} src={src} colour={colour} presence={presenceOf(online, idle)} />
        <Stack gap="xs" fill>
          <Text variant="name" truncate>
            {shownName}
          </Text>
          <Text variant="meta" tone="secondary" truncate>
            {line ?? (online ? (idle ? 'Idle' : 'Online') : 'Offline')}
          </Text>
          {state && (
            <Stack direction="row" gap="xs">
              <Icon name={state.icon} size="xs" tone={call?.mic === 'on' && !call.deafened ? 'positive' : 'secondary'} />
              <Stack gap="xs" fill>
                <Text variant="meta" tone="secondary" truncate>
                  {state.text}
                </Text>
              </Stack>
            </Stack>
          )}
        </Stack>
        {menu}
      </Stack>
    </Card>
  );
}

/** The card with your profile, your connection and the call you are in. */
export function UserCardConnected(): JSX.Element {
  const navigate = useNavigate();
  const { user } = useCurrentUser();
  const connection = useConnectionState();
  const model = useCallBarModel(false);
  const { blobUrl } = useAuthenticatedImage(user?.avatarUrl ?? null);
  const requestSignOut = useSignOutRequest();
  const ownPresence = useUserPresence(user?.id ?? '', user !== undefined);
  const openProfile = useContext(UserProfileContext)?.openProfile;
  const access = useInstanceAdminAccess();
  const isAdmin = access.ready && hasInstanceAdmin(access);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const closeShortcuts = useCallback(() => setShortcutsOpen(false), []);

  // While a join runs the card says so (the model already names the room being joined).
  const line = model ? `${model.phase === 'connecting' ? 'Joining' : 'In'} ${model.place.name}` : (user?.status ?? null);
  return (
    <>
    <UserCard
      name={user ? user.displayName || user.username : null}
      src={blobUrl ?? undefined}
      colour={personColour(user?.id)}
      online={connection === 'connected'}
      idle={ownPresence === 'away'}
      line={line || null}
      call={model ? callFromModel(model) : null}
      onSettings={() => startTransition(() => navigate('/settings'))}
      // Your own profile Sheet (#848 C4, U2), with Edit profile; the old shell's dialog only where there is no Lounge provider.
      onProfile={() => (user && openProfile ? openProfile(user.id) : startTransition(() => navigate('/profile')))}
      onSignOut={requestSignOut}
      onInstanceAdmin={isAdmin ? () => startTransition(() => navigate('/admin')) : undefined}
      onShortcuts={() => setShortcutsOpen(true)}
    />
    <ShortcutSheet open={shortcutsOpen} onClose={closeShortcuts} />
    </>
  );
}
