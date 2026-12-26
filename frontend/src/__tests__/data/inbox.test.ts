/**
 * The inbox's pure model (data/inbox.ts): which tab a location shows, the old `?group=` link, a conversation and a
 * notification as rows, the merge of the All tab and the rows' times.
 */
import { describe, it, expect } from 'vitest';
import type { DmGroupResponseDto, NotificationDto } from '../../api-client/types.gen';
import {
  dmGroupIdFromPath,
  inboxRows,
  inboxTabFromLocation,
  inboxTabPath,
  inboxTime,
  isMentionNotification,
  legacyGroupRedirect,
  toDmConversation,
  toInboxMention,
  type DmConversation,
  type InboxMention,
} from '../../data/inbox';

const AT = '2026-11-20T10:00:00.000Z';
const person = (id: string, username: string, displayName: string | null = null, avatarUrl: string | null = null) => ({
  id: `m-${id}`,
  userId: id,
  joinedAt: AT,
  user: { id, username, displayName, avatarUrl },
});

function group(overrides: Partial<DmGroupResponseDto> = {}): DmGroupResponseDto {
  return {
    id: 'dm-1',
    isGroup: false,
    name: null,
    createdAt: AT,
    members: [person('me', 'alexk'), person('u-gracie', 'gracie', 'Gracie', 'file-gracie')],
    lastMessage: null,
    ...overrides,
  };
}

const context = { me: 'me', unread: () => 0, presence: () => 'offline' as const, callDmGroupId: null };

function notification(overrides: Partial<NotificationDto> = {}): NotificationDto {
  return {
    id: 'n-1',
    type: 'USER_MENTION',
    channelName: 'general',
    userId: 'me',
    messageId: 'msg-1',
    channelId: 'ch-1',
    directMessageGroupId: null,
    communityId: 'c-1',
    authorId: 'u-aiko',
    parentMessageId: null,
    read: false,
    dismissed: false,
    createdAt: AT,
    author: { id: 'u-aiko', username: 'aiko', displayName: null, avatarUrl: null },
    message: { spans: [{ type: 'PLAINTEXT', text: '@alexk did you see the clip' }] } as NotificationDto['message'],
    ...overrides,
  };
}

describe('inbox tabs in the URL', () => {
  it('reads All, Messages and Mentions from the path and query', () => {
    expect(inboxTabFromLocation('/direct-messages', '')).toBe('all');
    expect(inboxTabFromLocation('/notifications/', '')).toBe('mentions');
    expect(inboxTabFromLocation('/direct-messages', '?tab=messages')).toBe('messages');
    expect(inboxTabFromLocation('/direct-messages', '?tab=nonsense')).toBe('all');
    expect(inboxTabFromLocation('/notifications', '')).toBe('mentions');
    expect(inboxTabFromLocation('/notifications', '?tab=messages')).toBe('mentions');
  });

  it('writes each tab as a path that reads back as the same tab', () => {
    for (const tab of ['all', 'messages', 'mentions'] as const) {
      const [pathname, query = ''] = inboxTabPath(tab).split('?');
      expect(inboxTabFromLocation(pathname, query ? `?${query}` : '')).toBe(tab);
    }
    expect(inboxTabPath('mentions')).toBe('/notifications');
  });
});

describe('legacyGroupRedirect', () => {
  it('turns ?group= (and its highlight) into the conversation route', () => {
    expect(legacyGroupRedirect('?group=dm-1')).toBe('/direct-messages/dm-1');
    expect(legacyGroupRedirect('?group=dm-1&highlight=msg-9')).toBe('/direct-messages/dm-1?highlight=msg-9');
  });

  it('reads the conversation a path shows (the inbox island marks it current)', () => {
    expect(dmGroupIdFromPath('/direct-messages/dm-1')).toBe('dm-1');
    expect(dmGroupIdFromPath('/direct-messages/dm-1/')).toBe('dm-1');
    expect(dmGroupIdFromPath('/direct-messages')).toBeNull();
    expect(dmGroupIdFromPath('/direct-messages/dm-1/more')).toBeNull();
    expect(dmGroupIdFromPath('/notifications')).toBeNull();
  });

  it('ignores a search with no group, or ids that are not ids', () => {
    expect(legacyGroupRedirect('')).toBeNull();
    expect(legacyGroupRedirect('?tab=messages')).toBeNull();
    expect(legacyGroupRedirect('?group=../../settings')).toBeNull();
    expect(legacyGroupRedirect('?group=dm-1&highlight=<x>')).toBe('/direct-messages/dm-1');
  });
});

describe('toDmConversation', () => {
  it('a 1:1: the other person, their presence, the last message and its time', () => {
    const dm = toDmConversation(
      group({ lastMessage: { id: 'x', authorId: 'u-gracie', sentAt: '2026-11-21T08:00:00.000Z', spans: [{ type: 'PLAINTEXT', text: 'bringing  the\ngood snacks' }] as never } }),
      { ...context, unread: (id) => (id === 'dm-1' ? 3 : 0), presence: (id) => (id === 'u-gracie' ? 'online' : 'offline') },
    );
    expect(dm).toEqual({
      id: 'dm-1',
      name: 'Gracie',
      isGroup: false,
      people: [{ id: 'u-gracie', name: 'Gracie', username: 'gracie', avatarFileId: 'file-gracie' }],
      preview: 'bringing the good snacks',
      at: '2026-11-21T08:00:00.000Z',
      unread: 3,
      presence: 'online',
      inCall: false,
    });
  });

  it('maps an idle 1:1 partner to away; a group has no presence', () => {
    const away = toDmConversation(group(), { ...context, presence: () => 'away' });
    expect(away.presence).toBe('away');
    const groupDm = toDmConversation(group({ isGroup: true }), { ...context, presence: () => 'away' });
    expect(groupDm.presence).toBeNull();
  });

  it('a group: the author before the words ("You:" for your own), no presence, the call mark', () => {
    const members = [person('me', 'alexk'), person('u-db', 'dropbear'), person('u-pri', 'pri')];
    const theirs = toDmConversation(
      group({ id: 'dm-g', isGroup: true, members, lastMessage: { id: 'x', authorId: 'u-pri', sentAt: AT, spans: [{ type: 'PLAINTEXT', text: 'squad up in 10' }] as never } }),
      { ...context, callDmGroupId: 'dm-g' },
    );
    expect(theirs).toMatchObject({ name: 'dropbear, pri', preview: 'pri: squad up in 10', presence: null, inCall: true, isGroup: true });
    expect(theirs.people.map((p) => p.name)).toEqual(['dropbear', 'pri']);
    const mine = toDmConversation(
      group({ id: 'dm-g', isGroup: true, members, lastMessage: { id: 'x', authorId: 'me', sentAt: AT, spans: [{ type: 'PLAINTEXT', text: 'omw' }] as never } }),
      context,
    );
    expect(mine.preview).toBe('You: omw');
  });

  it('a message with no words reads "Message"; no message is no preview and the creation time', () => {
    const attachmentOnly = toDmConversation(group({ lastMessage: { id: 'x', authorId: 'u-gracie', sentAt: AT, spans: [] } }), context);
    expect(attachmentOnly.preview).toBe('Message');
    const fresh = toDmConversation(group({ createdAt: '2026-01-02T00:00:00.000Z' }), context);
    expect(fresh.preview).toBeNull();
    expect(fresh.at).toBe('2026-01-02T00:00:00.000Z');
  });

  it('a mention in the words reads as its text', () => {
    const dm = toDmConversation(
      group({ lastMessage: { id: 'x', authorId: 'u-gracie', sentAt: AT, spans: [{ type: 'USER_MENTION', userId: 'me', text: '@alexk' }, { type: 'PLAINTEXT', text: ' lunch?' }] as never } }),
      context,
    );
    expect(dm.preview).toBe('@alexk lunch?');
  });

  it('strips bidi overrides from the preview', () => {
    const dm = toDmConversation(
      group({ lastMessage: { id: 'x', authorId: 'u-gracie', sentAt: AT, spans: [{ type: 'PLAINTEXT', text: 'evil‮txt.exe' }] as never } }),
      context,
    );
    expect(dm.preview).not.toContain('‮');
  });

  it('no name while the current user is unknown (the derived name leaves them out)', () => {
    expect(toDmConversation(group(), { ...context, me: undefined }).name).toBeNull();
    expect(toDmConversation(group({ name: 'Friday LAN' }), { ...context, me: undefined }).name).toBe('Friday LAN');
  });
});

describe('mentions', () => {
  it("keeps every notification but a DM's (the Messages tab has those), thread replies included", () => {
    expect(isMentionNotification(notification())).toBe(true);
    expect(isMentionNotification(notification({ type: 'THREAD_REPLY' }))).toBe(true);
    expect(isMentionNotification(notification({ type: 'CHANNEL_MESSAGE' }))).toBe(true);
    expect(isMentionNotification(notification({ type: 'SPECIAL_MENTION' }))).toBe(true);
    expect(isMentionNotification(notification({ type: 'DIRECT_MESSAGE', channelId: null, directMessageGroupId: 'dm-1' }))).toBe(false);
    // A mention inside a DM is that DM's unread, counted once.
    expect(isMentionNotification(notification({ channelId: null, directMessageGroupId: 'dm-1' }))).toBe(false);
    // Except a thread reply, which the DM's unread count skips.
    expect(isMentionNotification(notification({ type: 'THREAD_REPLY', channelId: null, directMessageGroupId: 'dm-1' }))).toBe(true);
  });

  it('a thread reply in a DM: no channel to name, and the conversation at the thread parent', () => {
    const inDm = { type: 'THREAD_REPLY', communityId: null, channelId: null, channelName: null, directMessageGroupId: 'dm-1' } as const;
    const reply = toInboxMention(notification({ ...inDm, parentMessageId: 'p-1' }));
    expect(reply.title).toBe('aiko replied in a thread');
    expect(reply.isMention).toBe(false);
    expect(reply.path).toBe('/direct-messages/dm-1?highlight=p-1');
    expect(toInboxMention(notification({ ...inDm, parentMessageId: null })).path).toBe('/direct-messages/dm-1');
  });

  it('a DM thread reply that mentions you comes as a DIRECT_MESSAGE with its parent: listed, as a thread reply', () => {
    const sent = notification({ type: 'DIRECT_MESSAGE', communityId: null, channelId: null, channelName: null, directMessageGroupId: 'dm-1', parentMessageId: 'p-1', message: null });
    expect(isMentionNotification(sent)).toBe(true);
    const row = toInboxMention(sent);
    expect(row.title).toBe('aiko replied in a thread');
    expect(row.preview).toBe('Replied in a thread');
    expect(row.path).toBe('/direct-messages/dm-1?highlight=p-1');
    expect(row.isMention).toBe(false);
  });

  it('a mention: "aiko in #general", its words, and the chat jumped to the message', () => {
    expect(toInboxMention(notification())).toEqual({
      id: 'n-1',
      title: 'aiko in #general',
      preview: '@alexk did you see the clip',
      author: { id: 'u-aiko', name: 'aiko', username: 'aiko', avatarFileId: null },
      at: AT,
      read: false,
      isMention: true,
      path: '/community/c-1/channel/ch-1?highlight=msg-1',
    });
  });

  it('a thread reply opens its thread; one with no channel name says what happened', () => {
    const reply = toInboxMention(notification({ type: 'THREAD_REPLY', parentMessageId: 'p-1' }));
    expect(reply.title).toBe('aiko replied in #general');
    expect(reply.path).toBe('/community/c-1/channel/ch-1?highlight=p-1&thread=p-1');
    // The parent was deleted: the reply isn't in the channel's timeline, so just the channel.
    expect(toInboxMention(notification({ type: 'THREAD_REPLY', parentMessageId: null })).path).toBe('/community/c-1/channel/ch-1');
    expect(toInboxMention(notification({ channelName: null })).title).toBe('aiko mentioned you');
    expect(toInboxMention(notification({ channelName: null, type: 'SPECIAL_MENTION' })).title).toBe('aiko mentioned everyone');
  });

  it('an @mention written in a thread reply opens that thread too', () => {
    const mention = toInboxMention(notification({ type: 'USER_MENTION', parentMessageId: 'p-1' }));
    expect(mention.title).toBe('aiko in #general');
    expect(mention.path).toBe('/community/c-1/channel/ch-1?highlight=p-1&thread=p-1');
    expect(toInboxMention(notification({ type: 'SPECIAL_MENTION', parentMessageId: 'p-1' })).path).toBe(
      '/community/c-1/channel/ch-1?highlight=p-1&thread=p-1',
    );
  });

  it('only @mentions carry the mention mark: thread replies and channel messages are rows, not mentions', () => {
    expect(toInboxMention(notification({ type: 'USER_MENTION' })).isMention).toBe(true);
    expect(toInboxMention(notification({ type: 'SPECIAL_MENTION' })).isMention).toBe(true);
    expect(toInboxMention(notification({ type: 'THREAD_REPLY', parentMessageId: 'p-1' })).isMention).toBe(false);
    expect(toInboxMention(notification({ type: 'CHANNEL_MESSAGE' })).isMention).toBe(false);
  });

  it('no author is "Someone"; no words is the type; no community or channel is no link', () => {
    const bare = toInboxMention(notification({ author: undefined, message: null, communityId: null }));
    expect(bare.title).toBe('Someone in #general');
    expect(bare.preview).toBe('Mentioned you');
    expect(bare.path).toBeNull();
  });
});

describe('inboxRows', () => {
  const dm = (id: string, at: string) => ({ id, at }) as DmConversation;
  const mention = (id: string, at: string) => ({ id, at }) as InboxMention;
  const dms = [dm('a', '2026-11-20T10:00:00Z'), dm('b', '2026-11-20T12:00:00Z')];
  const mentions = [mention('m', '2026-11-20T11:00:00Z')];

  it('All merges both, newest first', () => {
    expect(inboxRows('all', dms, mentions).map((row) => row.key)).toEqual(['dm:b', 'mention:m', 'dm:a']);
  });

  it('Messages and Mentions show only their own', () => {
    expect(inboxRows('messages', dms, mentions).map((row) => row.key)).toEqual(['dm:b', 'dm:a']);
    expect(inboxRows('mentions', dms, mentions).map((row) => row.key)).toEqual(['mention:m']);
  });
});

describe('inboxTime', () => {
  const now = new Date(2026, 10, 20, 21, 0);

  it('the clock today, "Yesterday", the day this year, the year before that', () => {
    expect(inboxTime(new Date(2026, 10, 20, 8, 24).toISOString(), now, 'en-US')).toBe('8:24 AM');
    expect(inboxTime(new Date(2026, 10, 19, 23, 59).toISOString(), now, 'en-US')).toBe('Yesterday');
    expect(inboxTime(new Date(2026, 10, 3, 12, 0).toISOString(), now, 'en-US')).toBe('Nov 3');
    expect(inboxTime(new Date(2025, 10, 3, 12, 0).toISOString(), now, 'en-US')).toBe('Nov 3, 2025');
  });

  it('a date that is not one shows nothing', () => {
    expect(inboxTime('not a date', now)).toBe('');
  });
});
