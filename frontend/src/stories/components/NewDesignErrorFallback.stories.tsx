/**
 * What shows in place of the new design when its shell crashed or could not be loaded: "Use the old design" keeps the
 * page and shows it in the old shell for this tab.
 */
import { NewDesignErrorFallback } from '../../components/AppErrorFallback';
import { defineComponent } from '../fixtures/componentStory';
import { bigCommunityScenario } from '../fixtures/scenarios';

const noop = () => undefined;
const render = () => <NewDesignErrorFallback onBack={noop} onRetry={noop} />;

export const Failed = defineComponent(bigCommunityScenario, render);

export const FailedNarrow320 = defineComponent(bigCommunityScenario, render, { maxWidth: 320 });
FailedNarrow320.meta = { viewports: ['phone'] };
