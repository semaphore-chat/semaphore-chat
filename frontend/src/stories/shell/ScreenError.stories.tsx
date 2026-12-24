/**
 * A screen of the app that could not be shown (shell/lounge/frame/ScreenError.tsx): Try again, Reload and the way
 * back. In a call it says that Reload ends it.
 */
import { AppFrame } from '../../kit';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import { ScreenError } from '../../shell/lounge/frame/ScreenError';
import { defineComponent } from '../fixtures/componentStory';
import { KitFrameStage } from '../fixtures/kitStory';
import { bigCommunityScenario } from '../fixtures/scenarios';

const story = (inCall: boolean) =>
  defineComponent(
    bigCommunityScenario,
    () => (
      <KitFrameStage mode="dark">
        <AppFrame>
          <ScreenError onRetry={() => undefined} />
        </AppFrame>
      </KitFrameStage>
    ),
    { maxWidth: false, voiceState: inCall ? { contextType: VoiceSessionType.Channel, isConnected: true } : undefined },
  );

export const Failed = story(false);

export const InCall = story(true);

export const InCallPhone = story(true);
InCallPhone.meta = { viewports: ['phone'] };
