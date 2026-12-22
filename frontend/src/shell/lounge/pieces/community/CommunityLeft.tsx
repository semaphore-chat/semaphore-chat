/**
 * The left island of a community screen (design §3.3, PR 6): the community's header and its menu,
 * the text channels and the voice rooms. The user's own card is the island's footer (the frame puts
 * `UserCardConnected` in ThreeIslands' `leftFooter` at compact and wide). The frame gives it the route's ids (no `useParams` in a piece).
 *
 * Data: `useCommunity`, `useCommunitySettingsAccess` (the menu), `useCommunityPresence` (the header's
 * "N online", no number while it is unknown), `useCommunityChannels` (only the server's
 * filtered list), `useUnreadSummary`, a `VoiceRoomCardConnected` per room.
 *
 * The header's "N online" opens the frame's members (`useScreenChrome`) while they are not beside the list. A
 * tapped channel row is busy until its screen (the old shell's chat) takes over. The community is remembered for
 * the classic Home tab (`utils/lastCommunity`).
 */
import { startTransition, useCallback, useEffect, useMemo, useRef, useState, type JSX, type ReactNode } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { Button, Stack, Text, useQueryLoadState, useToasts, useWidthRange, type RowActionsRequest } from '../../../../kit';
import { useCommunity } from '../../../../data/communities';
import { hasCommunitySettings, useCommunitySettingsAccess } from '../../../../data/communitySettings';
import { COMMUNITIES_PATH, communitySettingsPath } from '../../../loungeRoutes';
import { sortCommunityChannels, useCommunityChannels } from '../../../../data/channels';
import { useMutedChannels } from '../../../../data/channelNotifications';
import type { Channel } from '../../../../types/channel.type';
import { useCommunityPresence, useIdentityCache } from '../../../../data/members';
import { useUnreadSummary } from '../../../../data/unread';
import { useAuthenticatedImage } from '../../../../hooks/useAuthenticatedImage';
import { useMarkCommunityRead } from '../../../../hooks/useMarkCommunityRead';
import { isPermanentAccessError } from '../../../../utils/httpError';
import { rememberLastCommunity } from '../../../../utils/lastCommunity';
import { noteVoiceChannels } from '../../../voiceChannelMemory';
import { rememberActivatedRow } from '../../../routeMemory';
import { useScreenChrome } from '../../screen';
import { useLoungeLinks } from '../../links';
import { CommunityHeader, type CommunityAction, type CommunityHeaderProps } from './CommunityHeader';
import { ChannelSection, SectionTitle, type ChannelItem, type ChannelSectionProps } from './ChannelSection';
import { useChannelDialogs } from '../channelAdmin/useChannelDialogs';
import { useChannelActions } from './useChannelActions';
import { VoiceRoomCardConnected } from './VoiceRoomCard';
import { useLeaveCommunityConfirm } from './leaveCommunity';

export interface CommunityLeftProps {
  communityId: string;
  /** The selected channel, when the route names one. */
  channelId: string | null;
}

export interface CommunityLeftViewProps {
  /** `notMember`: the server says this community is not yours (403/404). */
  access: 'ok' | 'notMember';
  header: CommunityHeaderProps;
  channels: ChannelSectionProps;
  /** The voice room cards, in order; none: no "Voice rooms" section. */
  rooms: readonly ReactNode[];
  /** "+" on the voice rooms' heading (`CREATE_CHANNEL`): create a room. */
  onCreateRoom?(): void;
  onLeave(): void;
  /** The channel dialogs (create, edit), rendered once with the island. */
  dialogs?: ReactNode;
}

export function CommunityLeftView({ access, header, channels, rooms, onCreateRoom, onLeave, dialogs }: CommunityLeftViewProps): JSX.Element {
  if (access === 'notMember') {
    return (
      <Stack gap="md">
        <Text variant="title" as="h2">
          You're not a member of this community
        </Text>
        <Text tone="secondary" as="p">
          Ask someone in it for an invite.
        </Text>
        <div>
          <Button onClick={onLeave}>Go to your communities</Button>
        </div>
      </Stack>
    );
  }
  return (
    <Stack gap="lg">
      <CommunityHeader {...header} />
      <ChannelSection {...channels} />
      {rooms.length > 0 && (
        <Stack gap="sm">
          <SectionTitle title="Voice rooms" onCreate={onCreateRoom} createLabel="Create voice room" />
          {rooms}
        </Stack>
      )}
      {dialogs}
    </Stack>
  );
}

const sameChannelItem = (a: ChannelItem, b: ChannelItem) =>
  a.name === b.name && a.unread === b.unread && a.mentions === b.mentions && a.isPrivate === b.isPrivate && a.announcement === b.announcement && a.muted === b.muted;

/** No text channel in the server's list (voice rooms have their own section). */
const noTextChannels = (data: Channel[]) => sortCommunityChannels(data).text.length === 0;

export function CommunityLeft({ communityId, channelId }: CommunityLeftProps): JSX.Element {
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const { community, status: communityStatus, error: communityError } = useCommunity(communityId);
  // "Community settings" when any of its sections is the user's to manage (Discord); each section keeps its own gate.
  const settingsAccess = useCommunitySettingsAccess(communityId);
  const canOpenSettings = hasCommunitySettings(settingsAccess);
  const rights = settingsAccess.channels;
  // The community's own online count: no member pages, no instance-wide presence for a header.
  const aroundCount = useCommunityPresence(communityId).data?.onlineCount ?? null;
  const { text, voice, status, error, query } = useCommunityChannels(communityId);
  const unread = useUnreadSummary();
  const range = useWidthRange();
  // At wide the button gives way to the island as it shows: `showRight` moves focus into the island.
  const { rightOpen, panel, showRight: onShowMembers } = useScreenChrome();
  const { blobUrl } = useAuthenticatedImage(community?.avatarFileId ?? null);
  // Loaded channels stay through a failed refetch (a toast says so); the error face only with nothing to show.
  const channelsState = useQueryLoadState(query, { notifyId: 'lounge-channels', resetKey: communityId, isEmpty: noTextChannels });

  const textIds = useMemo(() => text.map((channel) => channel.id), [text]);
  const muted = useMutedChannels(textIds);
  const freshItems = useMemo<ChannelItem[]>(
    () =>
      text.map((channel) => {
        const counts = unread.channel(channel.id);
        return {
          id: channel.id,
          name: channel.name,
          unread: counts.unread > 0,
          mentions: counts.mentions,
          isPrivate: channel.isPrivate,
          announcement: channel.preset === 'ANNOUNCEMENT',
          muted: muted.has(channel.id),
        };
      }),
    [text, unread, muted],
  );
  // An unchanged channel keeps its object, so its memoised row skips the render.
  const channelItems = useIdentityCache(freshItems, sameChannelItem);

  // Leave is every member's (the server refuses the owner, and the dialog shows why); only once the community loaded.
  const leaveConfirm = useLeaveCommunityConfirm(communityId, community?.name ?? 'this community');
  const requestLeave = leaveConfirm.request;
  const canLeave = communityStatus === 'success';
  const toasts = useToasts();
  const onMarkReadFailure = useCallback((message: string) => toasts.show({ tone: 'danger', message }), [toasts]);
  const { unread: anyUnread, markRead } = useMarkCommunityRead(communityId, onMarkReadFailure);
  const actions = useMemo<CommunityAction[]>(
    () => [...(canLeave ? (['markRead'] as const) : []), ...(canOpenSettings ? (['settings'] as const) : []), ...(canLeave ? (['leave'] as const) : [])],
    [canOpenSettings, canLeave],
  );
  const onAction = useCallback(
    (action: CommunityAction) => {
      if (action === 'settings') startTransition(() => navigate(communitySettingsPath(communityId)));
      else if (action === 'leave') requestLeave();
      else markRead();
    },
    [navigate, communityId, requestLeave, markRead],
  );
  const links = useLoungeLinks();
  const hrefFor = useCallback((id: string) => links.channel(communityId, id), [links, communityId]);
  // The row whose screen is loading: only on the path it was tapped from. A later hash change that is not
  // that row's (Back before the chat showed, another link) clears it.
  const [pending, setPending] = useState<{ path: string; id: string } | null>(null);
  const busyId = pending !== null && pending.path === pathname ? pending.id : null;
  const onActivate = useCallback(
    (id: string) => {
      rememberActivatedRow(pathname, id);
      setPending({ path: pathname, id });
    },
    [pathname],
  );
  useEffect(() => {
    if (busyId === null) return undefined;
    const href = hrefFor(busyId);
    const onHashChange = () => {
      if (window.location.hash !== href) setPending(null);
    };
    window.addEventListener('hashchange', onHashChange);
    return () => window.removeEventListener('hashchange', onHashChange);
  }, [busyId, hrefFor]);

  // The classic Home tab returns to the community last opened, in either shell. Only one that loaded:
  // a community the user cannot open (not a member, deleted) must not become where Home leads.
  const communityLoaded = communityStatus === 'success';
  useEffect(() => {
    if (communityLoaded) rememberLastCommunity(communityId);
  }, [communityId, communityLoaded]);

  // A voice room's id is a first-render hint for the channel screen's kind: a cold link to it is the stage before the
  // list is in (the list's own type replaces the hint).
  useEffect(() => {
    if (voice.length > 0) noteVoiceChannels(voice.map((room) => room.id));
  }, [voice]);

  // "+" on the headings and a gear on each row, with the Channels section's gates (Discord's sidebar).
  const { openCreate, openEdit, dialogs } = useChannelDialogs(communityId, { webhooks: rights.webhooks });
  // The latest list, read when a gear is pressed: the callback keeps its identity, so no memoised row renders again.
  const latestChannels = useRef(query.data);
  useEffect(() => {
    latestChannels.current = query.data;
  }, [query.data]);
  const onCreateChannel = useCallback(() => openCreate('TEXT'), [openCreate]);
  const onCreateRoom = useCallback(() => openCreate('VOICE'), [openCreate]);
  const onEditChannel = useCallback(
    (id: string) => {
      const channel = latestChannels.current?.find((entry) => entry.id === id);
      if (channel) openEdit(channel);
    },
    [openEdit],
  );

  const { ask: askChannelActions, element: channelActions } = useChannelActions();
  const onOpenActions = useCallback(
    (id: string, request: RowActionsRequest) => {
      const channel = latestChannels.current?.find((entry) => entry.id === id);
      if (channel) askChannelActions({ channelId: id, name: channel.name, request });
    },
    [askChannelActions],
  );

  const notMember =
    (communityStatus === 'error' && isPermanentAccessError(communityError)) ||
    (status === 'error' && isPermanentAccessError(error));

  return (
    <>
    <CommunityLeftView
      access={notMember ? 'notMember' : 'ok'}
      header={{
        name: community?.name ?? (communityStatus === 'error' ? 'Community' : null),
        src: blobUrl ?? undefined,
        aroundCount,
        actions,
        unread: anyUnread,
        onAction,
        onShowMembers,
        // At wide the members can be an island beside the list; below it they are always a Sheet over it.
        membersShown: range === 'wide' && rightOpen && panel === null,
      }}
      channels={{
        channels: channelItems,
        selectedId: channelId,
        hrefFor,
        onActivate,
        state: channelsState,
        hasRooms: voice.length > 0,
        busyId,
        onCreate: rights.create ? onCreateChannel : undefined,
        onEdit: rights.update ? onEditChannel : undefined,
        onOpenActions,
      }}
      rooms={voice.map((room) => (
        <VoiceRoomCardConnected key={room.id} room={room} communityId={communityId} onEdit={rights.update ? openEdit : undefined} />
      ))}
      onCreateRoom={rights.create ? onCreateRoom : undefined}
      onLeave={() => startTransition(() => navigate(COMMUNITIES_PATH))}
      dialogs={rights.create || rights.update ? dialogs : undefined}
    />
    {/* Outside the view: the island turns to "not a member" when the server agrees, mid-question. */}
    {leaveConfirm.dialog}
    {channelActions}
    </>
  );
}
