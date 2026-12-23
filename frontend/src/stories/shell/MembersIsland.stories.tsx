/**
 * "Who's around" (shell/lounge/pieces/MembersIsland.tsx, design §3.4): one group per role, Online and Offline in the
 * members region of the real template, an island at wide and an open Sheet below. Views with the
 * mock-ups' sample data.
 */
import type { JSX } from 'react';
import { MembersIsland, type MembersIslandProps } from '../../shell/lounge/pieces/MembersIsland';
import { CommunityLeftView } from '../../shell/lounge/pieces/community/CommunityLeft';
import type { ModeName } from '../../theme/derive/derivePalette';
import { AROUND, AWAY, CHANNELS, failed, groupedMembers, HEADER, HOSTS, IDLE_MEMBER_GROUPS, loading, manyMembers, MEMBER_GROUPS, noop, NOW, ready } from '../fixtures/loungeCommunity';
import { CommunityPage } from '../fixtures/LoungeCommunityPage';

function Members({ mode, ...props }: Partial<MembersIslandProps> & { mode?: ModeName }): JSX.Element {
  return (
    <CommunityPage
      mode={mode}
      phonePane="centre"
      rightOpen
      left={
        <CommunityLeftView
          access="ok"
          header={HEADER}
          onLeave={noop}
          channels={{ channels: CHANNELS, selectedId: 'ch-general', hrefFor: (id) => `#${id}`, state: ready() }}
          rooms={[]}
        />
      }
      right={
        <MembersIsland
          groups={MEMBER_GROUPS}
          aroundCount={9}
          allLoaded
          onLoadMore={noop}
          loadingMore={false}
          state={ready()}
          onOpenProfile={noop}
          now={NOW}
          {...props}
        />
      }
    />
  );
}

const sixty = manyMembers(60);
const threeHundred = manyMembers(300);

/** The mock-up (the ui-review shots cover phone, tablet and desktop): Admin (1), Moderators (2), Online (6) and Offline (4, one a moderator), "9 online". */
export const Default = () => <Members />;

/** Two members idle (a moderator and a regular): the away dot, and they stay in their Online groups. */
export const IdleMembers = () => <Members groups={IDLE_MEMBER_GROUPS} />;

/** The same, light: the offline names stay readable. */
export const Light = () => <Members mode="light" />;

/** 60 members, every page loaded: three roles, Online, Offline. */
export const Sixty = () => <Members {...sixty} aroundCount={20} />;

/** 300 members, three pages loaded of more: no number in the header, Show more at the end. */
export const ThreeHundred = () => <Members {...threeHundred} aroundCount={null} allLoaded={false} />;

/** Several hoisted roles, each with its online members; the rest under Online. */
export const SeveralRoles = () => (
  <Members
    groups={groupedMembers([
      ...HOSTS,
      { ...HOSTS[2], id: 'u-tess', name: 'Tess', role: 'Event hosts', statusText: null },
      { ...HOSTS[2], id: 'u-bo', name: 'bo', role: 'Event hosts', statusText: 'running trivia' },
      ...AROUND,
    ])}
    aroundCount={11}
  />
);

/** Nobody has a role: no role groups. */
export const NoRoles = () => <Members groups={groupedMembers([...AROUND, ...AWAY.filter((m) => !m.role)])} aroundCount={6} />;

/** Everyone is offline: one Offline group, greyed. */
export const AllOffline = () => <Members groups={groupedMembers(AWAY)} aroundCount={0} />;

/** Long names and status text cut with an ellipsis; the role pill stays. */
export const LongStatus = () => (
  <Members
    groups={groupedMembers([
      {
        ...HOSTS[0],
        name: 'Samira-the-longest-username-on-this-instance',
        statusText: 'keeping the server warm while everyone else sleeps through the patch window',
        role: 'Server administrator',
      },
      ...HOSTS.slice(1),
      ...AROUND,
    ])}
  />
);

/** More pages to load and the next one on its way: Show more is busy, no number yet. */
export const ShowMoreLoading = () => <Members aroundCount={null} allLoaded={false} loadingMore />;

/** Loading: row skeletons. */
export const Loading = () => <Members state={loading()} aroundCount={null} />;

/** No members to show. */
export const Empty = () => <Members groups={[]} state={ready(true)} aroundCount={null} />;

/** The members failed to load: Try again. */
export const LoadError = () => <Members state={failed()} aroundCount={null} />;

const PINK = '#FF8FB8';
const AMBER = '#E0C060';
const TEAL = '#5ED1D1';

/** Role colours and groups apart (#1285): Admin grouped and coloured; a coloured role with no group (pri, Online); a grouped role with no colour. */
export const RoleColours = () => (
  <Members
    groups={groupedMembers([
      { ...HOSTS[0], colour: PINK },
      ...HOSTS.slice(1),
      ...AROUND.map((m) => (m.id === 'u-pri' ? { ...m, role: 'Regulars', colour: TEAL, roleGrouped: false } : m)),
      ...AWAY,
    ])}
    aroundCount={9}
  />
);

/** The same, light: each colour is moved until it reads. Black and white stored colours turn grey in one of the modes. */
export const RoleColoursLight = () => (
  <Members
    mode="light"
    groups={groupedMembers([
      { ...HOSTS[0], colour: '#ffff66' },
      { ...HOSTS[1], colour: '#ffffff' },
      { ...HOSTS[2], colour: '#000080' },
      ...AROUND.map((m, i) => (i < 2 ? { ...m, role: 'Regulars', colour: i === 0 ? AMBER : '#000000', roleGrouped: false } : m)),
      ...AWAY,
    ])}
  />
);

/** A long coloured role and name. */
export const RoleColoursLongName = () => (
  <Members
    groups={groupedMembers([
      { ...HOSTS[0], name: 'Samira-the-longest-username-on-this-instance', role: 'Keepers of the very long role name indeed', colour: PINK },
      ...AROUND,
    ])}
  />
);

const crowd = manyMembers(330);

/** More than 100 in a group: the first 100 rows, then "Show more". The online list is cut too: the true count and a line. */
export const Truncated = () => (
  <Members
    groups={crowd.groups.map((group) => (group.key === 'online' ? { ...group, count: 4200 } : group))}
    shownOnline={1000}
    aroundCount={4210}
  />
);

/** A cut list whose members shown are all in role groups: no "Online" heading, the line stays above the groups. */
export const TruncatedRoleGroupsOnly = () => <Members groups={groupedMembers(HOSTS)} shownOnline={1000} aroundCount={4210} />;
