/**
 * The inbox island's pure parts: its tabs' words, a row's link, and one load face for the lists a tab shows.
 */
import type { LoadController } from '../../../../kit';
import { dmConversationPath, type DmConversation, type InboxRow, type InboxTab } from '../../../../data/inbox';
import { presenceWord } from '../../../../data/presence';

export const INBOX_TABS: readonly InboxTab[] = ['all', 'messages', 'mentions'];
export const TAB_LABEL: Record<InboxTab, string> = { all: 'All', messages: 'Messages', mentions: 'Mentions' };

export const EMPTY: Record<InboxTab, { title: string; body: string }> = {
  all: { title: 'Nothing here yet', body: 'Direct messages and mentions of you show up here.' },
  messages: { title: 'No messages yet', body: 'Your direct messages and group chats show up here.' },
  mentions: { title: 'No mentions yet', body: 'When someone @mentions you or replies in your thread, it shows up here.' },
};

/** The href of a row: a conversation's route, or the chat a mention is in; none for a mention with no channel. Pure. */
export function inboxRowHref(row: InboxRow): string | undefined {
  if (row.kind === 'dm') return `#${dmConversationPath(row.dm.id)}`;
  return row.mention.path === null ? undefined : `#${row.mention.path}`;
}

/**
 * One face for several loads (All shows both lists): an error wins (Try again retries every failed one), then
 * loading; with every load settled, the rows decide between empty and ready. Pure.
 */
export function combineLoads(states: readonly LoadController[], hasRows: boolean): LoadController {
  const failed = states.filter((state) => state.status === 'error');
  if (failed.length > 0) {
    const shown = failed[0];
    return {
      ...shown,
      retry: () => failed.forEach((state) => state.retry()),
    };
  }
  const refresh = () => states.forEach((state) => state.refresh());
  const refreshByUser = states.some((state) => state.refreshByUser);
  const base = { error: null, retryable: true, refreshByUser, refresh, retry: refresh };
  if (states.some((state) => state.status === 'loading')) return { ...base, status: 'loading' };
  if (!hasRows) return { ...base, status: 'empty' };
  const refreshing = states.some((state) => state.status === 'refreshing');
  return { ...base, status: refreshing ? 'refreshing' : 'ready' };
}


/** "2 new messages, in call, online": what the row's trailing slot and avatar say, for its name. Pure. */
export function dmTrailingLabel(dm: DmConversation): string | undefined {
  const parts = [
    dm.encrypted ? 'encrypted' : null,
    dm.unread > 0 ? newMessages(dm.unread) : null,
    dm.inCall ? 'in call' : null,
    dm.presence === null ? null : presenceWord(dm.presence),
  ].filter((part): part is string => part !== null);
  return parts.length > 0 ? parts.join(', ') : undefined;
}


/** "1 new message", "4 new messages". Pure. */
export function newMessages(count: number): string {
  return count === 1 ? '1 new message' : `${count} new messages`;
}

export const NEW_DM_TITLE = 'New message';

/** The New message picker's primary button: one person is a message, two or more a group. Pure. */
export function newDmActionLabel(count: number): string {
  return count > 1 ? 'Create group' : 'Message';
}
