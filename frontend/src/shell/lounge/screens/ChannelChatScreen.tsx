/**
 * A channel's route at `/community/:communityId/channel/:channelId`, the new shell's at every width (PR 10c-2b, C3).
 * One path serves both kinds: the screen picks by the channel's type (V1d). A text channel is the chat (`chat`, the
 * chat fixture's descriptor without `links`: Back, a channel mention, the dock and the "All communities" sheet lead to
 * the app's routes). A voice channel is its room (`stage`), the same template as the stage fixture, with the community's
 * frame (dock, left island, call slot) kept mounted between this screen and the community home, and between a chat and
 * a room. The channel's search (`.../search`) is its own screen (`ChannelSearchScreen`).
 *
 * A phone shows the centre (the chat) with Back to the community's home; the right content is the channel's members
 * (a private channel's own members), a Sheet. At compact and wide the community's list is beside the chat (no Back);
 * the members are the right island at wide, and a thread, the pins or the search take its place.
 *
 * The kind is known once the community's channel list is in (`useRouteChannel`). Before that, the voice channels the
 * shell has seen (`voiceChannelMemory`) are the stage: the first render of a link to the call you are in is the room,
 * never the chat's loading rows.
 */
import { lazy, useCallback, useEffect, useRef, type JSX } from 'react';
import { ChannelType } from '../../../types/channel.type';
import { useVoice } from '../../../contexts/VoiceContext';
import { roomMode } from '../../../data/voiceStage';
import { usePendingVoiceJoin } from '../../../data/voiceJoin';
import { useRecoveryPending } from '../../../data/voiceRecovery';
import { knownVoiceChannels } from '../../voiceChannelMemory';
import type {
  ChannelScreen,
  LoungeParams,
  LoungeScreenProps,
  StageScreen,
  ThreeIslandsScreen,
} from '../screen';
import { CentreSkeleton } from '../pieces/CentreSkeleton';
import { ChannelMembersIsland } from '../pieces/ChannelMembersIsland';
import { useUrlLeft } from '../useUrlLeft';
import { useChannelTitle, useRouteChannel } from './chat/channelTitle';
import { ChannelChat } from './chat/ChannelChat';

const VoiceRoom = lazy(() => import('./room/VoiceRoom'));

const channelChatScreen: ThreeIslandsScreen = {
  template: 'threeIslands',
  place: 'community',
  phonePane: 'centre',
  Centre: ChannelChat,
  right: ChannelMembersIsland,
  rightLabel: 'Members',
  useTitle: useChannelTitle,
};

/** Whether the room on screen is the call you are in (or being joined): its own controls then replace the bar. */
function useShowsCall(params: LoungeParams): boolean {
  const state = useVoice();
  const channelId = params.channelId ?? '';
  const mode = roomMode(state, channelId, useRecoveryPending(channelId), usePendingVoiceJoin());
  return mode === 'joining' || mode === 'inCall';
}

function useRoomTitle(params: LoungeParams): string | null {
  const { channel } = useRouteChannel(params);
  return channel === null ? null : channel.name;
}

/** Tells that the room has been on screen: effects run only once its chunk is in and it has committed. */
function OnShown({ onShown }: { onShown: () => void }): null {
  useEffect(onShown, [onShown]);
  return null;
}

/**
 * The room, unless the URL left it while its chunk was loading (#1590). A navigation is a transition: until the next
 * screen's module is in, this one stays on screen, and the room would appear under the next screen's address.
 */
function Stage(props: LoungeScreenProps): JSX.Element {
  const left = useUrlLeft();
  const shown = useRef(false);
  const markShown = useCallback(() => {
    shown.current = true;
  }, []);
  // A room already on screen stays until the next screen is ready, as every other screen does.
  if (!shown.current && left) return <CentreSkeleton />;
  return (
    <>
      <VoiceRoom {...props} />
      <OnShown onShown={markShown} />
    </>
  );
}

const roomScreen: StageScreen = {
  template: 'stage',
  place: 'community',
  Stage,
  useShowsCall,
  useTitle: useRoomTitle,
};

/**
 * The channel's kind: `stage` for a voice channel, `chat` otherwise, once the list is in; before that, the memory's
 * voice ids are the stage and everything else is the chat's loading rows (null).
 */
function useKind(params: LoungeParams): 'chat' | 'stage' | null {
  const { channel, status } = useRouteChannel(params);
  if (status === 'success') {
    return channel?.type === ChannelType.VOICE ? 'stage' : 'chat';
  }
  return knownVoiceChannels().has(params.channelId ?? '') ? 'stage' : null;
}

/**
 * The kind before `useKind` has reported, without a hook: the memory's voice ids are the stage on the first render.
 */
function initialKind(params: LoungeParams): 'chat' | 'stage' | null {
  return knownVoiceChannels().has(params.channelId ?? '') ? 'stage' : null;
}

const channelScreen: ChannelScreen = {
  template: 'byChannel',
  useKind,
  initialKind,
  chat: channelChatScreen,
  stage: roomScreen,
};

export default channelScreen;
