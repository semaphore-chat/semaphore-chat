import { SpanType } from '@prisma/client';
import type { DatabaseService } from '@/database/database.service';
import { sanitizeChannelMentionSpans } from '@/common/utils/channel-mention-span.utils';
import { sanitizeEmojiSpans } from '@/common/utils/emoji-span.utils';
import { assertMessageLength } from '@/common/utils/message-length.utils';
import { flattenSpansToText } from '@/common/utils/text.utils';
import type { CreateMessageSpanDto } from '../dto/create-message.dto';
import type {
  Place,
  PostAuthor,
  PreparedContent,
  PreparedSpan,
  ReadableContent,
} from './post.types';

export interface ContentDeps {
  db: Pick<
    DatabaseService,
    'user' | 'community' | 'aliasGroup' | 'channel' | 'customEmoji'
  >;
  canViewChannel: (userId: string, channelId: string) => Promise<boolean>;
}

/** Only the fields a span is stored with; whatever else came in is dropped. */
function toSpanFields(span: CreateMessageSpanDto): PreparedSpan {
  return {
    type: span.type,
    text: span.text ?? null,
    userId: span.userId ?? null,
    specialKind: span.specialKind ?? null,
    communityId: span.communityId ?? null,
    channelId: span.channelId ?? null,
    aliasId: span.aliasId ?? null,
    emojiId: span.type === SpanType.EMOJI ? (span.emojiId ?? null) : null,
    bold: span.bold ?? null,
    italic: span.italic ?? null,
    strikethrough: span.strikethrough ?? null,
    code: span.code ?? null,
  };
}

const MENTIONS = [
  { type: SpanType.USER_MENTION, key: 'userId' },
  { type: SpanType.ALIAS_MENTION, key: 'aliasId' },
  { type: SpanType.COMMUNITY_MENTION, key: 'communityId' },
] as const;

type MentionKey = (typeof MENTIONS)[number]['key'];

/** The ids under `key`, each once. */
const idsIn = (spans: PreparedSpan[], key: MentionKey) => [
  ...new Set(spans.flatMap((s) => (s[key] ? [s[key]] : []))),
];

/**
 * A mention of a user or community that doesn't exist, or of an alias group
 * that isn't one of the place's community, no longer resolves: it is stored as
 * plain text, with its text kept. No span keeps such an id.
 */
async function resolveMentions(
  db: ContentDeps['db'],
  spans: PreparedSpan[],
  channelId: string | null,
): Promise<PreparedSpan[]> {
  const userIds = idsIn(spans, 'userId');
  const communityIds = idsIn(spans, 'communityId');
  const aliasIds = idsIn(spans, 'aliasId');

  const found = async (
    ids: string[],
    find: () => Promise<{ id: string }[]>,
  ): Promise<Set<string>> =>
    new Set(ids.length > 0 ? (await find()).map(({ id }) => id) : []);

  const known: Record<MentionKey, Set<string>> = {
    userId: await found(userIds, () =>
      db.user.findMany({
        where: { id: { in: userIds } },
        select: { id: true },
      }),
    ),
    communityId: await found(communityIds, () =>
      db.community.findMany({
        where: { id: { in: communityIds } },
        select: { id: true },
      }),
    ),
    // A DM belongs to no community, so it has no alias groups
    aliasId: await found(channelId ? aliasIds : [], async () => {
      const channel = await db.channel.findUnique({
        where: { id: channelId! },
        select: { communityId: true },
      });
      return channel
        ? db.aliasGroup.findMany({
            where: { id: { in: aliasIds }, communityId: channel.communityId },
            select: { id: true },
          })
        : [];
    }),
  };

  return spans.map((span) => {
    const resolved = { ...span };
    for (const { type, key } of MENTIONS) {
      const id = resolved[key];
      if (!id || known[key].has(id)) continue;
      resolved[key] = null;
      if (span.type === type) resolved.type = SpanType.PLAINTEXT;
    }
    return resolved;
  });
}

/**
 * The only code that reads message text on the way in: what of it is stored,
 * what it is searched by, and which files it carries. Throws if the text is
 * too long.
 */
export async function prepareContent(
  deps: ContentDeps,
  content: ReadableContent,
  place: Place,
  /** Null when nobody can be named, such as an edit of an authorless one. */
  by: PostAuthor | null,
): Promise<PreparedContent> {
  const { db } = deps;
  const { channelId } = place;

  // Emoji of another community, or of none, become their :shortcode: text
  const emojiSafe = await sanitizeEmojiSpans(
    db,
    content.spans.map(toSpanFields),
    channelId,
  );
  // #channel mentions: same community, visible to the author, no name stored
  const channelSafe = await sanitizeChannelMentionSpans(
    db,
    emojiSafe,
    channelId,
    by && 'userId' in by ? by.userId : null,
    deps.canViewChannel,
  );
  const spans = await resolveMentions(db, channelSafe, channelId);

  // After cleaning: a downgraded channel mention can change the text.
  assertMessageLength(spans);

  return {
    spans,
    searchText: flattenSpansToText(spans),
    attachments: [...new Set(content.attachments)],
  };
}
