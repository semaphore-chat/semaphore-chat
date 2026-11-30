/**
 * The Lounge's voice room (the `stage` template's centre): what the room shows depends on `roomMode`.
 *
 * - prejoin and rejoining, and a room you are not in while your call is elsewhere: `RoomPreJoin`.
 * - joining and inCall: `RoomCall`, with the room's own controls (which tell the frame to leave its call bar out).
 *
 * Nothing joins on arrival: the only join is a press on a join button. Arriving on the room you are already in just
 * shows the call. One lazy chunk (the room and its tiles); it holds no livekit-client values.
 */
import { useCallback, useState, type JSX } from 'react';
import { Text } from '../../../../kit';
import { roomMode } from '../../../../data/voiceStage';
import { useVoiceStage } from '../../../../data/voiceStage';
import { useRecoveryPending } from '../../../../data/voiceRecovery';
import { voiceJoinMode } from '../../../../data/voiceJoin';
import { useJoinVoiceRoom, useVoiceRoomPeople } from '../../../../data/voiceRoom';
import { useChannelPermissions } from '../../../../hooks/useChannelPermissions';
import { useVoiceConnection } from '../../../../hooks/useVoiceConnection';
import type { Channel } from '../../../../types/channel.type';
import type { LoungeScreenProps } from '../../screen';
import { useRouteChannel } from '../chat/channelTitle';
import { RoomCall } from './RoomCall';
import { RoomConnection } from './RoomConnection';
import { RoomControls } from './RoomControls';
import { RoomPreJoin } from './RoomPreJoin';

function ConnectedCall({ channel, communityId }: { channel: Channel; communityId: string }): JSX.Element {
  const stage = useVoiceStage(channel);
  return (
    <RoomCall
      name={channel.name}
      stage={stage}
      controls={<RoomControls />}
      connection={<RoomConnection />}
      communityId={communityId}
    />
  );
}

function ConnectedPreJoin({ channel, communityId, rejoining }: { channel: Channel; communityId: string; rejoining: boolean }): JSX.Element {
  const { state } = useVoiceConnection();
  const people = useVoiceRoomPeople(channel);
  const { can } = useChannelPermissions(communityId, channel.id);
  const join = useJoinVoiceRoom();
  const [pending, setPending] = useState(false);
  const mode = voiceJoinMode({ connect: can('connect'), speak: can('speak') });
  const inCallElsewhere = state.isConnected || state.isConnecting;
  const elsewhere = inCallElsewhere ? state.channelName || state.dmGroupName || null : null;

  const onJoin = useCallback(
    (options?: { startMuted?: boolean }) => {
      setPending(true);
      // A press while a join runs is 'busy': that one leaves the running join to clear the flag.
      void join(channel, communityId, options).then((outcome) => {
        if (outcome !== 'busy') setPending(false);
      });
    },
    [join, channel, communityId],
  );

  return (
    <RoomPreJoin
      name={channel.name}
      people={people.people}
      count={people.count}
      mode={mode}
      rejoining={rejoining}
      elsewhere={elsewhere}
      joining={pending}
      onJoin={onJoin}
    />
  );
}

function Room({ channel, communityId }: { channel: Channel; communityId: string }): JSX.Element {
  const { state } = useVoiceConnection();
  const recovering = useRecoveryPending(channel.id);
  const mode = roomMode(state, channel.id, recovering);
  if (mode === 'joining' || mode === 'inCall') return <ConnectedCall channel={channel} communityId={communityId} />;
  return <ConnectedPreJoin channel={channel} communityId={communityId} rejoining={mode === 'rejoining'} />;
}

export default function VoiceRoom({ params }: LoungeScreenProps): JSX.Element | null {
  const { channel, status } = useRouteChannel(params);
  if (channel === null) {
    return status === 'pending' ? null : <Text tone="secondary">This room is not available.</Text>;
  }
  return <Room channel={channel} communityId={params.communityId ?? channel.communityId} />;
}
