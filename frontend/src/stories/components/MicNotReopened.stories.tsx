import { useEffect } from 'react';
import { VoiceBottomBar } from '../../components/Voice';
import { ReplayBufferProvider } from '../../contexts/ReplayBufferContext';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import { setCallMicMuted, setMicTurnedOff } from '../../features/voice/callMic';
import { defineComponent } from '../fixtures/componentStory';
import { bigCommunityScenario, primaryCommunity, primaryVoiceChannel } from '../fixtures/scenarios';

/** A reconnect left the mic off: the old design's bar says so until dismissed or the mic is on again. */
function TurnedOff() {
  useEffect(() => {
    setCallMicMuted(true);
    setMicTurnedOff(true);
    return () => {
      setCallMicMuted(false);
      setMicTurnedOff(false);
    };
  }, []);
  return (
    <ReplayBufferProvider>
      <VoiceBottomBar />
    </ReplayBufferProvider>
  );
}

export const MicNotReopened = defineComponent(bigCommunityScenario, () => <TurnedOff />, {
  maxWidth: false,
  voiceState: {
    isConnected: true,
    contextType: VoiceSessionType.Channel,
    currentChannelId: primaryVoiceChannel.id,
    channelName: primaryVoiceChannel.name,
    communityId: primaryCommunity.id,
    isPrivate: false,
    createdAt: new Date().toISOString(),
  },
});
