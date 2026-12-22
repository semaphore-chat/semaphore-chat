/**
 * The classic community menus with "Mark all as read": the phone and tablet header's menu, and the desktop rail's
 * right-click menu. (The new design's menu is in `shell/CommunityLeft`.)
 */
import { useEffect, type JSX } from 'react';
import CommunityHeader from '../../components/Mobile/CommunityHeader';
import CommunityListItem from '../../components/CommunityList/CommunityListItem';
import { MobileNavigationProvider } from '../../components/Mobile/Navigation/MobileNavigationContext';
import { defineComponent } from '../fixtures/componentStory';
import { ClickOnMount } from '../fixtures/interactions';
import { bigCommunityScenario, generalChannel, primaryCommunity } from '../fixtures/scenarios';
import type { Community } from '../../types/community.type';

const UNREAD = { ...bigCommunityScenario, unreadByContextId: { [generalChannel.id]: { unreadCount: 3, mentionCount: 1 } } };
const READ = { ...bigCommunityScenario, unreadByContextId: {} };

const findOptions = (): HTMLElement | null => document.querySelector<HTMLElement>('button[aria-label="Community options"]');

/** Right-clicks the community in the rail once it shows (after the unread counts have had time to load). */
function RightClickOnMount(): JSX.Element | null {
  useEffect(() => {
    const timer = window.setTimeout(() => {
      const button = document.querySelector<HTMLElement>('[data-rail-story] button');
      button?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 120, clientY: 60 }));
    }, 500);
    return () => window.clearTimeout(timer);
  }, []);
  return null;
}

const header = (scenario: typeof UNREAD) =>
  defineComponent(
    scenario,
    () => (
      <MobileNavigationProvider>
        <CommunityHeader communityId={primaryCommunity.id} />
        <ClickOnMount find={findOptions} />
      </MobileNavigationProvider>
    ),
    { maxWidth: false },
  );

const rail = (scenario: typeof UNREAD) =>
  defineComponent(scenario, () => (
    <div data-rail-story style={{ width: 160 }}>
      <CommunityListItem community={primaryCommunity as unknown as Community} isExpanded />
      <RightClickOnMount />
    </div>
  ));

export const HeaderMenuUnread = header(UNREAD);

export const HeaderMenuNothingUnread = header(READ);

export const RailMenuUnread = rail(UNREAD);

export const RailMenuNothingUnread = rail(READ);
