import { SpanType } from '@prisma/client';
import { ErrorCode, MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import { createMockDatabase } from '@/test-utils';
import { type ContentDeps, prepareContent } from './message-content';
import type { Place, PostAuthor } from './post.types';
import type { CreateMessageSpanDto } from '../dto/create-message.dto';

describe('prepareContent', () => {
  let db: ReturnType<typeof createMockDatabase>;
  let canViewChannel: jest.Mock;

  const inChannel: Place = {
    channelId: 'channel-1',
    directMessageGroupId: null,
    parent: null,
  };
  const inDm: Place = {
    channelId: null,
    directMessageGroupId: 'dm-1',
    parent: null,
  };

  const author: PostAuthor = { userId: 'author' };
  const prepare = (
    spans: CreateMessageSpanDto[],
    {
      place = inChannel,
      by = author,
      attachments = [],
    }: { place?: Place; by?: PostAuthor; attachments?: string[] } = {},
  ) =>
    prepareContent(
      { db, canViewChannel } as unknown as ContentDeps,
      { kind: 'readable', spans, attachments },
      place,
      by,
    );

  const empty = {
    text: null,
    userId: null,
    specialKind: null,
    communityId: null,
    channelId: null,
    aliasId: null,
    emojiId: null,
    bold: null,
    italic: null,
    strikethrough: null,
    code: null,
  };

  beforeEach(() => {
    db = createMockDatabase();
    canViewChannel = jest.fn().mockResolvedValue(true);
    db.channel.findUnique.mockResolvedValue({ communityId: 'community-1' });
    db.channel.findMany.mockResolvedValue([]);
    db.user.findMany.mockResolvedValue([]);
    db.community.findMany.mockResolvedValue([]);
    db.aliasGroup.findMany.mockResolvedValue([]);
    db.customEmoji.findMany.mockResolvedValue([]);
  });

  it('keeps plain and special spans, with only the stored fields', async () => {
    const result = await prepare([
      { type: SpanType.PLAINTEXT, text: 'Hello', bold: true, x: 1 } as never,
      {
        type: SpanType.SPECIAL_MENTION,
        text: '@here',
        specialKind: 'here',
      },
      { type: SpanType.CODE_BLOCK, text: 'a()' },
    ]);

    expect(result.spans).toEqual([
      { ...empty, type: SpanType.PLAINTEXT, text: 'Hello', bold: true },
      {
        ...empty,
        type: SpanType.SPECIAL_MENTION,
        text: '@here',
        specialKind: 'here',
      },
      { ...empty, type: SpanType.CODE_BLOCK, text: 'a()' },
    ]);
    expect(result.searchText).toBe('hello @here a()');
    expect(db.user.findMany).not.toHaveBeenCalled();
    expect(db.channel.findUnique).not.toHaveBeenCalled();
  });

  describe.each([
    { type: SpanType.USER_MENTION, key: 'userId', model: 'user' },
    { type: SpanType.ALIAS_MENTION, key: 'aliasId', model: 'aliasGroup' },
    {
      type: SpanType.COMMUNITY_MENTION,
      key: 'communityId',
      model: 'community',
    },
  ] as const)('$type', ({ type, key, model }) => {
    const mention = { type, text: '@name', [key]: 'target' };

    it('is kept when it resolves', async () => {
      db[model].findMany.mockResolvedValue([{ id: 'target' }]);

      const { spans } = await prepare([mention]);

      expect(spans).toEqual([
        { ...empty, type, text: '@name', [key]: 'target' },
      ]);
    });

    it('becomes plain text when it does not', async () => {
      const result = await prepare([mention]);

      expect(result.spans).toEqual([
        { ...empty, type: SpanType.PLAINTEXT, text: '@name' },
      ]);
      expect(result.searchText).toBe('@name');
    });

    it('leaves no such id on another span', async () => {
      const { spans } = await prepare([
        { type: SpanType.PLAINTEXT, text: 'x', [key]: 'target' },
      ]);

      expect(spans).toEqual([
        { ...empty, type: SpanType.PLAINTEXT, text: 'x' },
      ]);
    });
  });

  it('leaves no emoji id on another span', async () => {
    const { spans } = await prepare([
      { type: SpanType.PLAINTEXT, text: 'x', emojiId: 'emoji-1' },
    ]);

    expect(spans).toEqual([{ ...empty, type: SpanType.PLAINTEXT, text: 'x' }]);
  });

  it('looks for alias groups only in the community of the channel', async () => {
    await prepare([
      { type: SpanType.ALIAS_MENTION, text: '@team', aliasId: 'alias-1' },
    ]);

    expect(db.aliasGroup.findMany).toHaveBeenCalledWith({
      where: { id: { in: ['alias-1'] }, communityId: 'community-1' },
      select: { id: true },
    });
  });

  it('makes an alias mention in a DM plain text', async () => {
    const { spans } = await prepare(
      [{ type: SpanType.ALIAS_MENTION, text: '@team', aliasId: 'alias-1' }],
      { place: inDm },
    );

    expect(spans[0]).toMatchObject({
      type: SpanType.PLAINTEXT,
      aliasId: null,
    });
    expect(db.aliasGroup.findMany).not.toHaveBeenCalled();
  });

  it('keeps a known emoji and turns an unknown one into its shortcode', async () => {
    db.customEmoji.findMany.mockResolvedValue([{ id: 'known' }]);

    const { spans } = await prepare([
      { type: SpanType.EMOJI, text: ':a:', emojiId: 'known' },
      { type: SpanType.EMOJI, text: ':b:', emojiId: 'unknown' },
    ]);

    expect(spans.map((s) => [s.type, s.emojiId])).toEqual([
      [SpanType.EMOJI, 'known'],
      [SpanType.PLAINTEXT, null],
    ]);
  });

  it('stores no channel name, for a channel the author may see or not', async () => {
    db.channel.findMany.mockResolvedValue([{ id: 'seen' }, { id: 'hidden' }]);
    canViewChannel.mockImplementation((_user, id) =>
      Promise.resolve(id === 'seen'),
    );

    const { spans } = await prepare([
      { type: SpanType.CHANNEL_MENTION, text: '#seen', channelId: 'seen' },
      { type: SpanType.CHANNEL_MENTION, text: '#hidden', channelId: 'hidden' },
    ]);

    expect(spans.map((s) => [s.type, s.text, s.channelId])).toEqual([
      [SpanType.CHANNEL_MENTION, null, 'seen'],
      [SpanType.PLAINTEXT, '#unknown-channel', null],
    ]);
    expect(canViewChannel).toHaveBeenCalledWith('author', 'seen');
  });

  it('keeps no channel mention of a webhook', async () => {
    const { spans } = await prepare(
      [{ type: SpanType.CHANNEL_MENTION, channelId: 'seen' }],
      { by: { webhookId: 'hook' } },
    );

    expect(spans[0].type).toBe(SpanType.PLAINTEXT);
    expect(canViewChannel).not.toHaveBeenCalled();
  });

  it('counts the length after the clean-up', async () => {
    // Fits as sent, too long once the mention reads "#unknown-channel"
    const text = 'x'.repeat(MAX_MESSAGE_LENGTH - 5);

    await expect(
      prepare([
        { type: SpanType.PLAINTEXT, text },
        { type: SpanType.CHANNEL_MENTION, channelId: 'gone' },
      ]),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.MESSAGE_TOO_LONG },
    });
  });

  it('accepts exactly the maximum length', async () => {
    await expect(
      prepare([
        { type: SpanType.PLAINTEXT, text: 'x'.repeat(MAX_MESSAGE_LENGTH) },
      ]),
    ).resolves.toBeDefined();
  });

  it('has no search text without text', async () => {
    expect((await prepare([])).searchText).toBeUndefined();
  });

  it('lists each file once, in the order first given', async () => {
    const { attachments } = await prepare([], {
      attachments: ['b', 'a', 'b', 'a'],
    });

    expect(attachments).toEqual(['b', 'a']);
  });
});
