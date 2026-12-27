/**
 * A community icon's actions on the dock (right-click, long press, the context-menu key), as Discord's server
 * menu: Mark as read, Invite people, Entrance sound, Community settings, Leave community. The last three are the header menu's
 * (`CommunityHeader`), with the same gates. A kit Menu at the cursor (or beside the icon for the keyboard); a
 * Sheet where the device is touch-first, as a channel row's actions are.
 *
 * The community's roles are read only here, once its actions were asked for.
 */
import { startTransition, useCallback, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import { Icon, ListRow, Menu, Sheet, Stack, useToasts, useWidthRange, type IconName, type MenuEntry, type RowActionsRequest } from '../../../../kit';
import { hasCommunitySettings, useCommunitySettingsAccess } from '../../../../data/communitySettings';
import { useTouchFirst } from '../../../../data/touchFirst';
import { useMarkCommunityRead } from '../../../../hooks/useMarkCommunityRead';
import { communitySettingsPath } from '../../../loungeRoutes';
import { LEAVE_LABEL, useLeaveCommunityConfirm } from './leaveCommunity';
import { ENTRANCE_TITLE } from '../../../../data/entranceSound';
import { useEntranceSoundDialog } from './useEntranceSoundDialog';

export type CommunityIconAction = 'markRead' | 'invite' | 'entrance' | 'settings' | 'leave';

const ACTION: Record<CommunityIconAction, { label: string; icon: IconName; tone?: 'danger' }> = {
  markRead: { label: 'Mark as read', icon: 'Check' },
  invite: { label: 'Invite people', icon: 'UserPlus' },
  entrance: { label: ENTRANCE_TITLE, icon: 'Music' },
  settings: { label: 'Community settings', icon: 'Settings' },
  leave: { label: LEAVE_LABEL, icon: 'LogOut', tone: 'danger' },
};

export interface CommunityIconActionsViewProps {
  open: boolean;
  name: string;
  /** How they were asked for: where the Menu opens. */
  request: RowActionsRequest;
  /** A Sheet, not a Menu. */
  touch: boolean;
  /** What the user may do, in menu order. */
  actions: readonly CommunityIconAction[];
  /** Something in the community is unread: "Mark as read" is off without. */
  unread: boolean;
  onAction(action: CommunityIconAction): void;
  onClose(): void;
}

export function CommunityIconActionsView({ open, name, request, touch, actions, unread, onAction, onClose }: CommunityIconActionsViewProps): JSX.Element {
  const off = (action: CommunityIconAction) => action === 'markRead' && !unread;

  if (!touch) {
    const items = actions.flatMap((action, index): MenuEntry[] => {
      const { label, icon, tone } = ACTION[action];
      const item: MenuEntry = {
        id: action,
        label,
        icon,
        disabled: off(action),
        ...(tone !== undefined && { tone }),
        onSelect: () => onAction(action),
      };
      // The danger item stands apart from the others.
      return tone === 'danger' && index > 0 ? [{ id: `${action}-divider`, divider: true }, item] : [item];
    });
    return (
      <Menu
        open={open}
        anchor={request.anchor}
        point={request.via === 'keyboard' ? undefined : { x: request.x, y: request.y }}
        onClose={onClose}
        label={`${name} menu`}
        items={items}
      />
    );
  }

  return (
    <Sheet open={open} onClose={onClose} title={name} opener={request.anchor}>
      <Stack gap="xs">
        {actions.map((action) => (
          <ListRow
            key={action}
            primary={ACTION[action].label}
            leading={<Icon name={ACTION[action].icon} />}
            disabled={off(action)}
            onClick={() => {
              onClose();
              onAction(action);
            }}
          />
        ))}
      </Stack>
    </Sheet>
  );
}

export interface CommunityIconTarget {
  communityId: string;
  name: string;
  request: RowActionsRequest;
}

export interface CommunityIconActionsProps {
  target: CommunityIconTarget;
  open: boolean;
  onClose(): void;
  /** The community is not the one on screen: leaving it keeps the user where they are. */
  elsewhere: boolean;
}

/** The connected actions of one community: mounted once they were asked for. */
export function CommunityIconActions({ target, open, onClose, elsewhere }: CommunityIconActionsProps): JSX.Element {
  const { communityId, name, request } = target;
  const navigate = useNavigate();
  const toasts = useToasts();
  const touch = useTouchFirst(useWidthRange());
  const access = useCommunitySettingsAccess(communityId);
  const onFailure = useCallback((message: string) => toasts.show({ tone: 'danger', message }), [toasts]);
  const { unread, markRead } = useMarkCommunityRead(communityId, onFailure);
  const leave = useLeaveCommunityConfirm(communityId, name, { stay: elsewhere });
  const entrance = useEntranceSoundDialog(communityId);
  const actions: CommunityIconAction[] = [
    'markRead',
    ...(access.sections.invites ? (['invite'] as const) : []),
    'entrance',
    ...(hasCommunitySettings(access) ? (['settings'] as const) : []),
    'leave',
  ];
  return (
    <>
      <CommunityIconActionsView
        open={open}
        name={name}
        request={request}
        touch={touch}
        actions={actions}
        unread={unread}
        onClose={onClose}
        onAction={(action) => {
          if (action === 'markRead') markRead();
          else if (action === 'leave') leave.request();
          else if (action === 'entrance') entrance.open();
          else startTransition(() => void navigate(communitySettingsPath(communityId, action === 'invite' ? 'invites' : undefined)));
        }}
      />
      {leave.dialog}
      {entrance.element}
    </>
  );
}
