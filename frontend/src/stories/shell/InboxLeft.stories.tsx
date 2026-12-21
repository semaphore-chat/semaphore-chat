/**
 * The inbox's left island (shell/lounge/pieces/InboxLeft.tsx, C4 I1a) in the real ThreeIslands template: the tabs All
 * / Messages / Mentions with their counts, conversations and mentions newest first. Views with the Inbox mock-up's
 * people; the connected island is in the `lounge-frame--inbox-*` stories. A phone shows the list.
 */
import { useState, type JSX } from 'react';
import { AppFrame, ChatPane, Stack, Text, ThreeIslands } from '../../kit';
import { AvatarCacheProvider } from '../../contexts/AvatarCacheContext';
import type { InboxTab } from '../../data/inbox';
import { InboxLeftView, type InboxLeftViewProps } from '../../shell/lounge/pieces/InboxLeft';
import type { ModeName } from '../../theme/derive/derivePalette';
import { KitFrameStage } from '../fixtures/kitStory';
import { SampleDock } from '../fixtures/layoutSamples';
import { failed, loading, noop, NOW, ready } from '../fixtures/loungeCommunity';
import { DMS } from '../fixtures/loungeInbox';
import { COUNTS, LONG_DMS, MENTIONS, manyDms, rowsFor } from '../fixtures/loungeInbox';

interface InboxOptions {
  mode?: ModeName;
  tab?: InboxTab;
  view?: Partial<InboxLeftViewProps>;
  /** The rows for a tab: the mock-up's unless given. */
  rows?: (tab: InboxTab) => InboxLeftViewProps['rows'];
}

function Inbox({ mode = 'dark', tab: initialTab = 'all', view, rows = (tab) => rowsFor(tab) }: InboxOptions): JSX.Element {
  // The tabs switch in a story too (the app's tab is in the URL).
  const [tab, setTab] = useState<InboxTab>(initialTab);
  return (
    <KitFrameStage mode={mode}>
      <AvatarCacheProvider>
        <AppFrame>
          <ThreeIslands
            dock={<SampleDock />}
            left={
              <InboxLeftView
                tab={tab}
                onTab={setTab}
                counts={COUNTS}
                rows={rows(tab)}
                state={ready()}
                now={NOW}
                onNewMessage={noop}
                markAll={tab === 'mentions' ? { onClick: noop, disabled: false, loading: false } : undefined}
                {...view}
              />
            }
            leftLabel="Inbox"
            centre={
              <ChatPane
                state={
                  <Stack gap="xs">
                    <Text variant="title" as="h1">
                      Your inbox
                    </Text>
                    <Text tone="secondary">Pick a conversation or a mention from the list.</Text>
                  </Stack>
                }
              />
            }
            centreLabel="Inbox"
            phonePane="left"
          />
        </AppFrame>
      </AvatarCacheProvider>
    </KitFrameStage>
  );
}

/** mira is idle: her row's avatar has the away dot (gracie stays online). */
export const IdlePartner = () => (
  <Inbox tab="messages" rows={(tab) => rowsFor(tab, DMS.map((dm) => (dm.id === 'mira' ? { ...dm, presence: 'away' as const } : dm)), [])} />
);

/** The mock-up: All 9, conversations and mentions newest first; gracie online, dropbear and pri 4 new, aiko's @. */
export const All = () => <Inbox />;

/** The same, light. */
export const AllLight = () => <Inbox mode="light" />;

/** Messages: conversations only. */
export const Messages = () => <Inbox tab="messages" />;

/** Mentions (`/notifications`): mentions only, unread ones bold with an @, Mark all read above them. */
export const Mentions = () => <Inbox tab="mentions" />;

/** Mentions with every one read: Mark all read is off. */
export const MentionsAllRead = () => (
  <Inbox
    tab="mentions"
    rows={(tab) => rowsFor(tab, [], MENTIONS.map((mention) => ({ ...mention, read: true })))}
    view={{ markAll: { onClick: noop, disabled: true, loading: false }, counts: { directMessages: 0, mentions: 0, total: 0 } }}
  />
);

/** No counts: nothing unread, the tabs carry no number. */
export const NothingUnread = () => <Inbox view={{ counts: { directMessages: 0, mentions: 0, total: 0 } }} />;

/** The lists loading. */
export const Loading = () => <Inbox view={{ state: loading() }} rows={() => []} />;

/** A list that failed: Try again. */
export const LoadFailed = () => <Inbox view={{ state: failed() }} rows={() => []} />;

/** Nothing yet, on All. */
export const EmptyAll = () => <Inbox view={{ state: ready(true), counts: { directMessages: 0, mentions: 0, total: 0 } }} rows={() => []} />;

/** No conversations yet. */
export const EmptyMessages = () => (
  <Inbox tab="messages" view={{ state: ready(true), counts: { directMessages: 0, mentions: 0, total: 0 } }} rows={() => []} />
);

/** No mentions yet. */
export const EmptyMentions = () => (
  <Inbox
    tab="mentions"
    view={{ state: ready(true), counts: { directMessages: 0, mentions: 0, total: 0 }, markAll: undefined }}
    rows={() => []}
  />
);

/** Long names and messages cut with an ellipsis; a 128 count reads 99+; your call is in the big group. */
export const LongNames = () => <Inbox tab="messages" rows={(tab) => rowsFor(tab, LONG_DMS, [])} />;

/** Sixty conversations: the island scrolls. */
export const ManyConversations = () => <Inbox tab="messages" rows={(tab) => rowsFor(tab, manyDms(60), [])} />;

/** The Friends entry above the tabs (C4 I3): friends online and a badge for the requests waiting on you. */
export const WithFriends = () => <Inbox view={{ friends: { online: 7, incoming: 2, current: false } }} />;

/** The Friends page is open: the entry is the current row (the accent pill). */
export const WithFriendsCurrent = () => <Inbox view={{ friends: { online: 7, incoming: 2, current: true } }} />;

/** The same, light. */
export const WithFriendsCurrentLight = () => <Inbox mode="light" view={{ friends: { online: 7, incoming: 2, current: true } }} />;

/** No requests and nobody online: no badge. */
export const WithFriendsQuiet = () => <Inbox view={{ friends: { online: 0, incoming: 0, current: false } }} />;
