/**
 * The classic shell's offer of the native app shows only after a delay: a story about it keeps the page busy until the
 * card is there, so its screenshot has it. `data-story-busy` is what the screenshot tools wait on (`useDriver`). Not
 * `useDriver` itself: importing the chat fixtures changes the ids, and so the avatar colours, of a story file's data.
 */
import { useEffect } from 'react';
import type { LadleStoryComponent } from './screenStory';

export function awaitingOffer(Story: LadleStoryComponent): LadleStoryComponent {
  const AwaitingStory: LadleStoryComponent = () => {
    useEffect(() => {
      const root = document.documentElement;
      let polls = 0;
      root.dataset.storyBusy = '1';
      const timer = setInterval(() => {
        // Gives up after 15 s: a story without the card must not stay busy.
        if (document.querySelector('[data-testid="native-app-offer"]') || ++polls > 150) {
          clearInterval(timer);
          delete root.dataset.storyBusy;
        }
      }, 100);
      return () => {
        clearInterval(timer);
        delete root.dataset.storyBusy;
      };
    }, []);
    return <Story />;
  };
  AwaitingStory.msw = Story.msw;
  AwaitingStory.path = Story.path;
  return AwaitingStory;
}
