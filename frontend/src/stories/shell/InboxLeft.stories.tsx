/**
 * The inbox's left island (shell/lounge/pieces/InboxLeft.tsx, C4 I1a) in the real ThreeIslands template: the tabs All
 * / Messages / Mentions with their counts, conversations and mentions newest first. Views with the Inbox mock-up's
 * people; the connected island is in the `lounge-frame--inbox-*` stories. A phone shows the list.
 */
import { useEffect, useState, type JSX, type ReactNode } from 'react';
import { AppFrame, ChatPane, Stack, Text, ThreeIslands, useWidthRange } from '../../kit';
import { useTouchFirst } from '../../data/touchFirst';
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
  // As the connected island: a phone or tablet width is touch-first (no hover buttons).
  const touch = useTouchFirst(useWidthRange());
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
                touch={touch}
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

const onAction = () => undefined;

/** Does something to the first mention once it is on screen (a story cannot hover or press). */
function OnFirstMention({ act, children }: { act: (row: HTMLElement) => void; children: ReactNode }): JSX.Element {
  useEffect(() => {
    let tries = 0;
    let handle = 0;
    const look = () => {
      const row = document.querySelector<HTMLElement>('[data-lounge-row^="mention:"]');
      if (row !== null) act(row);
      else if (++tries < 300) handle = requestAnimationFrame(look);
    };
    handle = requestAnimationFrame(look);
    return () => cancelAnimationFrame(handle);
  }, [act]);
  return <>{children}</>;
}

const focusRow = (row: HTMLElement) => row.focus({ focusVisible: true } as FocusOptions);
const rightClick = (row: HTMLElement) => row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
const longPress = (row: HTMLElement) =>
  row.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch', clientX: 20, clientY: 20 }));

const actionView = { onMentionAction: onAction };

/** A mention row with focus: Mark as read and Dismiss take the time's place (hover does the same). */
export const MentionHoverActions = () => (
  <OnFirstMention act={focusRow}>
    <Inbox tab="mentions" view={actionView} />
  </OnFirstMention>
);

/** The same, light. */
export const MentionHoverActionsLight = () => (
  <OnFirstMention act={focusRow}>
    <Inbox mode="light" tab="mentions" view={actionView} />
  </OnFirstMention>
);

/** Long names with the actions showing. */
export const MentionHoverActionsLongNames = () => (
  <OnFirstMention act={focusRow}>
    <Inbox
      tab="mentions"
      view={actionView}
      rows={(tab) =>
        rowsFor(
          tab,
          [],
          MENTIONS.map((mention) => ({ ...mention, title: `Bartholomew Featherstonehaugh-Cholmondeley in #a-very-long-channel-name` })),
        )
      }
    />
  </OnFirstMention>
);

/** Right-click or Shift+F10: the actions as a menu. */
export const MentionActionsMenu = () => (
  <OnFirstMention act={rightClick}>
    <Inbox tab="mentions" view={actionView} />
  </OnFirstMention>
);

/** Touch-first: no buttons on the rows; a long press opens the sheet. */
export const MentionActionsSheet = () => (
  <OnFirstMention act={longPress}>
    <Inbox tab="mentions" view={{ ...actionView, touch: true }} />
  </OnFirstMention>
);

/** The same, light. */
export const MentionActionsSheetLight = () => (
  <OnFirstMention act={longPress}>
    <Inbox mode="light" tab="mentions" view={{ ...actionView, touch: true }} />
  </OnFirstMention>
);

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

/** A reply in a DM's or group's thread is listed here too: no channel to name. */
export const MentionsDmThreadReply = () => (
  <Inbox
    tab="mentions"
    rows={(tab) =>
      rowsFor(tab, [], [
        {
          id: 'dm-reply',
          title: 'Mira replied in a thread',
          preview: 'the second draft reads much better',
          author: { id: 'u-mira', name: 'Mira', username: 'mira', avatarFileId: null },
          at: new Date(NOW - 20 * 60_000).toISOString(),
          read: false,
          isMention: false,
          path: '/direct-messages/mira?highlight=m-mira',
        },
        ...MENTIONS,
      ])
    }
  />
);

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
