/**
 * The Friends page (C4 I3), `shell/lounge/screens/FriendsScreen`: the real screen in the real frame, on the Friends
 * mock-up's people (`fixtures/loungeFriends`), with the inbox beside it (its Friends entry current) at compact and
 * wide, and on its own on a phone.
 *
 * States: Online, All (offline rows "Seen …"), Pending (Incoming and Sent), Blocked with rows and empty, Add friend
 * with a match in every state, every tab's empty state, loading, a failed load, long names, a filter with no match,
 * the More menu and the Block question; light; a phone's Online, Pending, Add friend and empty All.
 */
import { useEffect, useRef, type JSX, type ReactNode } from 'react';
import type { HttpHandler } from 'msw';
import { useLocation, useNavigate } from 'react-router-dom';
import { IncomingCallProvider } from '../../contexts/IncomingCallContext';
import { FRIENDS_PATH, LOUNGE_ROUTES } from '../../shell/loungeRoutes';
import { LoungeFrame } from '../../shell/lounge/frame/LoungeFrame';
import type { ModeName } from '../../theme/derive/derivePalette';
import { defineComponent } from '../fixtures/componentStory';
import { KitFrameStage } from '../fixtures/kitStory';
import { bigCommunityScenario } from '../fixtures/scenarios';
import { loungeCommunityHandlers } from '../fixtures/loungeCommunityHandlers';
import { loungeInboxHandlers } from '../fixtures/loungeInbox';
import { useDriver, wait, type DriverStep } from '../fixtures/edge/chat';
import {
  LONG_FRIENDS,
  LONG_PENDING,
  failing,
  loungeFriendsHandlers,
  pendingForever,
  type FriendsData,
} from '../fixtures/loungeFriends';

const route = LOUNGE_ROUTES.find((candidate) => candidate.path === FRIENDS_PATH)!;

/** Puts the story's router on `path` (the tab is in the URL), then shows the frame. */
function AtPath({ path, children }: { path: string; children: ReactNode }): JSX.Element | null {
  const navigate = useNavigate();
  const { pathname, search } = useLocation();
  const here = `${pathname}${search}` === path;
  useEffect(() => {
    if (!here) navigate(path, { replace: true });
  }, [here, navigate, path]);
  return here ? <>{children}</> : null;
}

function Frame({ mode }: { mode: ModeName }): JSX.Element {
  const root = useRef<HTMLDivElement>(null);
  return (
    <KitFrameStage mode={mode}>
      <IncomingCallProvider>
        <div ref={root} style={{ display: 'contents' }}>
          <LoungeFrame choice={{ route, params: {} }} rootRef={root} />
        </div>
      </IncomingCallProvider>
    </KitFrameStage>
  );
}

function Steps({ steps }: { steps: DriverStep[] }): null {
  useDriver([...steps, wait(400)]);
  return null;
}

/** Clicks an element (by selector and its text or `aria-label`) once it shows. */
const click = (selector: string, text: string): DriverStep => () => {
  const element = Array.from(document.querySelectorAll<HTMLElement>(selector)).find(
    (candidate) => candidate.textContent === text || candidate.getAttribute('aria-label') === text,
  );
  if (!element) return false;
  element.click();
  return true;
};

/** Types into a field (by its placeholder) as React sees typing. */
const type = (placeholder: string, value: string): DriverStep => () => {
  const input = document.querySelector<HTMLInputElement>(`input[placeholder="${placeholder}"]`);
  if (!input) return false;
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set?.call(input, value);
  input.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
};

interface StoryOptions {
  mode?: ModeName;
  data?: FriendsData;
  handlers?: HttpHandler[];
  steps?: () => DriverStep[];
}

const friendsStory = (path: string, { mode = 'dark', data, handlers = [], steps }: StoryOptions = {}) =>
  defineComponent(
    bigCommunityScenario,
    () => (
      <AtPath path={path}>
        <Frame mode={mode} />
        {steps && <Steps steps={steps()} />}
      </AtPath>
    ),
    {
      maxWidth: false,
      extraHandlers: [...handlers, ...loungeFriendsHandlers(data), ...loungeInboxHandlers, ...loungeCommunityHandlers],
    },
  );

const ONLINE = FRIENDS_PATH;
const ALL = `${FRIENDS_PATH}?tab=all`;
const PENDING = `${FRIENDS_PATH}?tab=pending`;
const BLOCKED = `${FRIENDS_PATH}?tab=blocked`;
const ADD = `${FRIENDS_PATH}?add=1`;
const searchTom = () => [type('Search by username', 'tom'), wait(900)];

/** Online: the mock-up's seven under moss.social, the inbox's Friends entry current. */
export const Online = friendsStory(ONLINE);
export const OnlineLight = friendsStory(ONLINE, { mode: 'light' });

/** All: online first, then offline rows with when they were last here. */
/** chlo and pri are idle: the away dot and "Idle" under their names, still in the Online tab. */
export const OnlineIdle = friendsStory(ONLINE, { data: { idle: ['u-chlo', 'u-pri'] } });

export const All = friendsStory(ALL);
export const AllLight = friendsStory(ALL, { mode: 'light' });

/** Pending: Incoming (Accept, Decline) and Sent (Cancel) in one list; the tab's badge counts incoming. */
export const Pending = friendsStory(PENDING);
export const PendingLight = friendsStory(PENDING, { mode: 'light' });

/** Blocked, with people to unblock. */
export const Blocked = friendsStory(BLOCKED);

/** Blocked, empty (the mock-up's FriendsBlockedEmpty). */
export const BlockedEmpty = friendsStory(BLOCKED, { data: { blocked: [] } });
export const BlockedEmptyLight = friendsStory(BLOCKED, { mode: 'light', data: { blocked: [] } });

/** Add friend: "tom" typed, a match in every state, then the requests still waiting. */
export const AddFriend = friendsStory(ADD, { steps: searchTom });
export const AddFriendLight = friendsStory(ADD, { mode: 'light', steps: searchTom });

/** Add friend before typing. */
export const AddFriendIdle = friendsStory(ADD);

/** Add friend, nobody found. */
export const AddFriendNoMatch = friendsStory(ADD, { data: { search: [] }, steps: searchTom });

/** Every tab's empty state: no friends, nobody online, no requests. */
export const OnlineEmpty = friendsStory(ONLINE, { data: { online: [] } });
export const OnlineNoFriends = friendsStory(ONLINE, { data: { friends: [], online: [] } });
export const AllEmpty = friendsStory(ALL, { data: { friends: [], online: [] } });
export const PendingEmpty = friendsStory(PENDING, { data: { pending: { received: [], sent: [] } } });

/** Loading and a failed load. */
export const Loading = friendsStory(ONLINE, { handlers: [pendingForever('/api/friends')] });
export const LoadError = friendsStory(ONLINE, { handlers: [failing('/api/friends')] });
export const PendingError = friendsStory(PENDING, { handlers: [failing('/api/friends/requests')] });

/** Long and unbroken names and status lines: cut with an ellipsis, the buttons stay. */
export const LongNames = friendsStory(ALL, { data: { friends: LONG_FRIENDS, online: ['u-long', 'u-unbroken', 'u-aiko'] } });
export const LongNamesPending = friendsStory(PENDING, { data: { pending: LONG_PENDING } });

/** The filter with no match. */
export const FilterNoMatch = friendsStory(ALL, { steps: () => [type('Search friends', 'zzz')] });

/** A friend's More menu. */
export const MoreMenu = friendsStory(ONLINE, { steps: () => [click('button', 'More for chlo')] });

/** Block from the More menu asks first, and says they leave your friends. */
export const BlockQuestion = friendsStory(ONLINE, {
  steps: () => [click('button', 'More for chlo'), wait(250), click('[role="menuitem"]', 'Block')],
});

// A phone shows the page on its own: back to the inbox, the summary line, a round Add friend.
export const PhoneOnline = friendsStory(ONLINE);
PhoneOnline.meta = { viewports: ['phone'] };
export const PhoneOnlineLight = friendsStory(ONLINE, { mode: 'light' });
PhoneOnlineLight.meta = { viewports: ['phone'] };
export const PhonePending = friendsStory(PENDING);
PhonePending.meta = { viewports: ['phone'] };
export const PhoneAddFriend = friendsStory(ADD, { steps: searchTom });
PhoneAddFriend.meta = { viewports: ['phone'] };
export const PhoneAllEmpty = friendsStory(ALL, { data: { friends: [], online: [] } });
PhoneAllEmpty.meta = { viewports: ['phone'] };
export const PhoneLongNames = friendsStory(ALL, { data: { friends: LONG_FRIENDS, online: ['u-long'] } });
PhoneLongNames.meta = { viewports: ['phone'] };
