/**
 * The classic shell's offer of the native app shows only after a delay: a story about it waits, so its screenshot has
 * the card. Apart from fixtures/device, which every story loads (SandboxShell) and must not pull in the chat fixtures.
 */
import { useDriver } from './edge/chat';
import type { LadleStoryComponent } from './screenStory';

export function awaitingOffer(Story: LadleStoryComponent): LadleStoryComponent {
  const AwaitingStory: LadleStoryComponent = () => {
    useDriver([() => document.querySelector('[data-testid="native-app-offer"]') !== null]);
    return <Story />;
  };
  AwaitingStory.msw = Story.msw;
  AwaitingStory.path = Story.path;
  return AwaitingStory;
}
