/**
 * A hidden stage fixture (`/__lounge/community/:communityId/room/:channelId`): the `stage` template around the voice
 * room (`room/VoiceRoom`), the same room the real channel route shows for a voice channel (`ChannelChatScreen`), kept
 * for the stories and the stage's own tests. Without the fixtures asked for it is the not-found screen.
 *
 * At compact and wide the room is the centre of the community's frame (the dock, the channels and rooms, the call
 * bar); on a phone it is the full stage. While the room is the call you are in (`useShowsCall`), the room's controls
 * are the call's at every width: they register with the frame (`useStageCallControls`), which then leaves its call bar
 * out. In any other room the frame keeps its call bar.
 */
import { lazy, type JSX } from 'react';
import type { LoungeParams, LoungeScreenProps, StageScreen } from '../screen';
import { useVoice } from '../../../contexts/VoiceContext';
import { roomMode } from '../../../data/voiceStage';
import { usePendingVoiceJoin } from '../../../data/voiceJoin';
import { useRecoveryPending } from '../../../data/voiceRecovery';
import { useRouteChannel } from './chat/channelTitle';
import { FIXTURE_LINKS } from './fixtureLinks';

const VoiceRoom = lazy(() => import('./room/VoiceRoom'));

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

function Stage(props: LoungeScreenProps): JSX.Element {
  return <VoiceRoom {...props} />;
}

const stageFixtureScreen: StageScreen = {
  template: 'stage',
  place: 'community',
  Stage,
  useShowsCall,
  useTitle: useRoomTitle,
  links: FIXTURE_LINKS,
};

export default stageFixtureScreen;
