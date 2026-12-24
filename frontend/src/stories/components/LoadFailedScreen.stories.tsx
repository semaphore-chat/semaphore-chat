/**
 * What shows when the app's shell or a sign-in screen could not be loaded: Retry and Reload. "Still failing" and
 * "in a call" are reached by pressing Retry on a load that keeps failing.
 */
import { useEffect, useRef } from 'react';
import { LoadFailedScreen } from '../../components/AppErrorFallback';
import { defineComponent } from '../fixtures/componentStory';
import { bigCommunityScenario } from '../fixtures/scenarios';

const noop = () => undefined;
const stillFails = () => Promise.reject(new Error('offline'));

export const Failed = defineComponent(bigCommunityScenario, () => <LoadFailedScreen load={stillFails} onLoaded={noop} />);

export const FailedInCallNarrow320 = defineComponent(
  bigCommunityScenario,
  () => <LoadFailedScreen inCall load={stillFails} onLoaded={noop} />,
  { maxWidth: 320 },
);
FailedInCallNarrow320.meta = { viewports: ['phone'] };

/** In a call, after a Retry that failed: nothing reloads by itself. */
function RetriedInCall() {
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => root.current?.querySelector('button')?.click(), []);
  return (
    <div ref={root}>
      <LoadFailedScreen inCall load={stillFails} onLoaded={noop} />
    </div>
  );
}
export const StillFailingInCall = defineComponent(bigCommunityScenario, () => <RetriedInCall />);
