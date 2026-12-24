/** What shows when a render error escaped every closer boundary: the message and Reload. */
import { useEffect } from 'react';
import { AppErrorFallback } from '../../components/AppErrorFallback';
import { defineComponent } from '../fixtures/componentStory';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { setUpdateHeld } from '../../utils/swUpdate';

export const Crashed = defineComponent(bigCommunityScenario, () => <AppErrorFallback />, { maxWidth: false });

/** Reload held back: a web update is waiting and another tab is busy. */
function HeldByAnotherTab() {
  useEffect(() => {
    setUpdateHeld(true);
    return () => setUpdateHeld(false);
  }, []);
  return <AppErrorFallback />;
}
export const UpdateHeld = defineComponent(bigCommunityScenario, () => <HeldByAnotherTab />, { maxWidth: false });
