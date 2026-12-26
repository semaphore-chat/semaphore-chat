/**
 * The Lounge's voice room (the `stage` template's centre): what the room shows depends on `roomMode`.
 *
 * - prejoin and rejoining, and a room you are not in while your call is elsewhere: `RoomPreJoin`.
 * - joining and inCall: `RoomCall`, with the room's own controls (which tell the frame to leave its call bar out).
 *
 * Nothing joins on arrival: the only join is a press on a join button. Arriving on the room you are already in just
 * shows the call. A join started from a card is pending here from the press (its stage shows "Joining…" at once,
 * with no enabled Join), and a failure leaves you on this pre-join with the call slot's notice. One lazy chunk (the
 * room and its tiles); it holds no livekit-client values.
 */
import { useCallback, type JSX } from 'react';
import { Text } from '../../../../kit';
import { roomMode } from '../../../../data/voiceStage';
import { useVoiceStage } from '../../../../data/voiceStage';
import { useRecoveryPending } from '../../../../data/voiceRecovery';
import { usePendingVoiceJoin, voiceJoinMode } from '../../../../data/voiceJoin';
import { useCurrentUser } from '../../../../hooks/useCurrentUser';
import { useJoinVoiceRoom, useVoiceRoomPeople } from '../../../../data/voiceRoom';
import { VoiceSessionType } from '../../../../contexts/VoiceContext';
import { useChannelPermissions } from '../../../../hooks/useChannelPermissions';
import { useVoiceConnection } from '../../../../hooks/useVoiceConnection';
import { useVoiceSettings } from '../../../../hooks/useVoiceSettings';
import type { Channel } from '../../../../types/channel.type';
import type { LoungeScreenProps } from '../../screen';
import { useRouteChannel } from '../chat/channelTitle';
import { RoomCall } from './RoomCall';
import { RoomConnection } from './RoomConnection';
import { RoomControls } from './RoomControls';
import { RoomPreJoin } from './RoomPreJoin';
import { useCommunityBack } from '../../useCommunityBack';

function ConnectedCall({ channel, communityId, joining }: { channel: Channel; communityId: string; joining: boolean }): JSX.Element {
  const stage = useVoiceStage(channel);
  const { callLayout, setCallLayout } = useVoiceSettings();
  return (
    <RoomCall
      key={channel.id}
      callKey={channel.id}
      layout={callLayout}
      onLayoutChange={setCallLayout}
      name={channel.name}
      stage={stage}
      controls={<RoomControls joining={joining} />}
      connection={<RoomConnection />}
      communityId={communityId}
    />
  );
}

function ConnectedPreJoin({ channel, communityId, rejoining }: { channel: Channel; communityId: string; rejoining: boolean }): JSX.Element {
  const { state } = useVoiceConnection();
  const people = useVoiceRoomPeople(channel);
  const { user } = useCurrentUser();
  const { can } = useChannelPermissions(communityId, channel.id);
  const join = useJoinVoiceRoom();
  const { onBack } = useCommunityBack(communityId);
  // The shared join's pending state: while any join runs, this pre-join is locked, so there is never an enabled
  // Join during it (a join for another room locks this one too).
  const pendingJoin = usePendingVoiceJoin();
  const joining = pendingJoin === channel.id;
  const mode = voiceJoinMode({ connect: can('connect'), speak: can('speak') });
  const inCallElsewhere = state.isConnected || state.isConnecting;
  const elsewhere = inCallElsewhere ? state.channelName || state.dmGroupName || null : null;

  const onJoin = useCallback(
    (options?: { startMuted?: boolean }) => {
      void join(channel, communityId, options);
    },
    [join, channel, communityId],
  );

  return (
    <RoomPreJoin
      name={channel.name}
      people={people.people}
      youId={user?.id}
      count={people.count}
      mode={mode}
      rejoining={rejoining}
      elsewhere={elsewhere}
      joining={joining}
      locked={pendingJoin !== null}
      onJoin={onJoin}
      onBack={onBack}
    />
  );
}

function Room({ channel, communityId }: { channel: Channel; communityId: string }): JSX.Element {
  const { state } = useVoiceConnection();
  const recovering = useRecoveryPending(channel.id);
  const pendingJoin = usePendingVoiceJoin();
  const mode = roomMode(state, channel.id, recovering, pendingJoin);
  if (mode === 'joining' || mode === 'inCall') {
    // In this room, a pending join is the same join that connected: the call is here already, so its controls
    // replace the spinner as soon as LiveKit connects (the pending store clears later, after presence).
    const connectedHere =
      state.isConnected && state.contextType === VoiceSessionType.Channel && state.currentChannelId === channel.id;
    return <ConnectedCall channel={channel} communityId={communityId} joining={pendingJoin === channel.id && !connectedHere} />;
  }
  return <ConnectedPreJoin channel={channel} communityId={communityId} rejoining={mode === 'rejoining'} />;
}

export default function VoiceRoom({ params }: LoungeScreenProps): JSX.Element | null {
  const { channel, status } = useRouteChannel(params);
  if (channel === null) {
    return status === 'pending' ? null : <Text tone="secondary">This room is not available.</Text>;
  }
  return <Room channel={channel} communityId={params.communityId ?? channel.communityId} />;
}
