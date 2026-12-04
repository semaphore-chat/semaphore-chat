/**
 * The "New design" switch in the classic shell's Settings > Appearance card, off and on. The "on" stories turn the
 * setting on while they are mounted and put it back after, so the next story starts from the default.
 */
import { useEffect } from 'react';
import { AppearanceSettings } from '../../pages/SettingsPage';
import { useTheme } from '../../contexts/ThemeContext';
import { defineComponent } from '../fixtures/componentStory';
import { bigCommunityScenario } from '../fixtures/scenarios';

function WithNewDesign({ on }: { on: boolean }) {
  const { setNewDesign } = useTheme();
  useEffect(() => {
    setNewDesign(on);
    return () => setNewDesign(false);
  }, [on, setNewDesign]);
  return <AppearanceSettings />;
}

/** Off: people who said "No thanks" can still opt in here. */
export const Off = defineComponent(bigCommunityScenario, () => <WithNewDesign on={false} />);

/** On. */
export const On = defineComponent(bigCommunityScenario, () => <WithNewDesign on />);

/** On, at 320px wide (the hint wraps). */
export const OnNarrow320 = defineComponent(bigCommunityScenario, () => <WithNewDesign on />, { maxWidth: 320 });
OnNarrow320.meta = { viewports: ['phone'] };
