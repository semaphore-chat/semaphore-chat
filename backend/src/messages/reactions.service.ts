import {
  BadRequestException,
  ForbiddenException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { DatabaseService } from '@/database/database.service';
import { assertNotBlockedInDm } from '@/common/utils/user-block.utils';
import { lockDirectMessageGroupShared } from '@/channels/channel-lock.util';
import { chatEncryptedException } from '@/e2ee/e2ee-chat.errors';
import { isDmEncrypted } from '@/e2ee/e2ee-dm.util';
import { POST_TRANSACTION } from '@/common/utils/file-release.utils';
import { Message, MessageReaction, Prisma } from '@prisma/client';

type MessageWithReactions = Message & { reactions: MessageReaction[] };

type ReactionDb = Pick<
  Prisma.TransactionClient,
  'message' | 'messageReaction' | 'customEmoji' | 'channel' | 'membership'
>;

/**
 * Sentinel prefix for custom (community) emoji reactions. The full value stored
 * in `MessageReaction.emoji` is `custom:{customEmojiId}`. Unicode reactions are
 * stored verbatim.
 */
const CUSTOM_REACTION_PREFIX = 'custom:';

/** Maximum distinct emoji a single message can collect. */
const MAX_DISTINCT_REACTIONS = 50;

/**
 * Service for managing message reactions
 *
 * Adds and deletes rows of the MessageReaction junction table. The unique
 * constraint (messageId, emoji, userId) ensures idempotency.
 */
@Injectable()
export class ReactionsService {
  private readonly logger = new Logger(ReactionsService.name);

  constructor(private readonly databaseService: DatabaseService) {}

  /**
   * Add a reaction to a message.
   *
   * An insert that skips duplicates, so it is idempotent, also when the same
   * reaction is sent several times at once.
   *
   * @param messageId - ID of the message to react to
   * @param emoji - Emoji character/string
   * @param userId - ID of the user adding the reaction
   * @returns Updated message with reactions
   */
  async addReaction(
    messageId: string,
    emoji: string,
    userId: string,
  ): Promise<MessageWithReactions> {
    try {
      await this.databaseService.$transaction(async (tx) => {
        const found = await this.findMessageOrThrow(messageId, tx);
        const dmId = found.directMessageGroupId;
        // The DM row first, as a post takes it: a record being stored waits
        // for this reaction, and the check below sees one stored first.
        if (dmId && !(await lockDirectMessageGroupShared(tx, dmId))) {
          throw new NotFoundException(`Message ${messageId} not found`);
        }
        const message = dmId
          ? await this.findMessageOrThrow(messageId, tx)
          : found;

        // Same rule as sending and editing: a block stops new activity in a
        // 1:1 DM (a group DM and channels are unaffected). Removing one's own
        // reaction stays allowed.
        if (dmId) {
          if (await isDmEncrypted(tx, dmId)) throw chatEncryptedException();
          await assertNotBlockedInDm(tx, userId, dmId);
        }

        if (emoji.startsWith(CUSTOM_REACTION_PREFIX)) {
          await this.validateCustomReaction(message, emoji, userId, tx);
        }

        // Distinct reactions are capped per message; reacting with an emoji
        // that is already on the message stays allowed.
        const existingEmoji = await tx.messageReaction.findMany({
          where: { messageId },
          select: { emoji: true },
          distinct: ['emoji'],
        });
        if (
          existingEmoji.length >= MAX_DISTINCT_REACTIONS &&
          !existingEmoji.some((reaction) => reaction.emoji === emoji)
        ) {
          throw new BadRequestException(
            `A message can have at most ${MAX_DISTINCT_REACTIONS} distinct reactions`,
          );
        }

        await tx.messageReaction.createMany({
          data: [{ messageId, emoji, userId }],
          skipDuplicates: true,
        });
      }, POST_TRANSACTION);

      // Read after the commit: of two reactions at once, the later read has
      // both, and it is what everyone in the chat is told
      return await this.findMessageWithReactionsOrThrow(messageId);
    } catch (error) {
      if (
        error instanceof NotFoundException ||
        error instanceof ForbiddenException
      ) {
        throw error;
      }
      this.logger.error(`Error adding reaction to message ${messageId}`, error);
      throw error;
    }
  }

  /**
   * Remove a reaction from a message.
   *
   * Deletes the reaction row if it exists; no-op if it doesn't.
   *
   * @param messageId - ID of the message
   * @param emoji - Emoji character/string to remove
   * @param userId - ID of the user removing their reaction
   * @returns Updated message with reactions
   */
  async removeReaction(
    messageId: string,
    emoji: string,
    userId: string,
  ): Promise<MessageWithReactions> {
    try {
      await this.findMessageOrThrow(messageId);

      await this.databaseService.messageReaction.deleteMany({
        where: { messageId, emoji, userId },
      });

      return await this.findMessageWithReactionsOrThrow(messageId);
    } catch (error) {
      if (error instanceof NotFoundException) {
        throw error;
      }
      this.logger.error(
        `Error removing reaction from message ${messageId}`,
        error,
      );
      throw error;
    }
  }

  /**
   * Validate a `custom:{emojiId}` reaction sentinel:
   * - the emoji must exist,
   * - the message must belong to a channel in a community (not a DM),
   * - the emoji must belong to that same community,
   * - the reactor must be a member of that community.
   */
  private async validateCustomReaction(
    message: Message,
    emoji: string,
    userId: string,
    db: ReactionDb = this.databaseService,
  ): Promise<void> {
    const emojiId = emoji.slice(CUSTOM_REACTION_PREFIX.length);
    if (!emojiId) {
      throw new BadRequestException('Invalid custom emoji reaction');
    }

    const customEmoji = await db.customEmoji.findUnique({
      where: { id: emojiId },
    });
    if (!customEmoji) {
      throw new BadRequestException('Custom emoji not found');
    }

    if (!message.channelId) {
      throw new BadRequestException(
        'Custom emoji reactions are only available in communities',
      );
    }

    const channel = await db.channel.findUnique({
      where: { id: message.channelId },
      select: { communityId: true },
    });
    if (!channel || channel.communityId !== customEmoji.communityId) {
      throw new BadRequestException(
        'Custom emoji does not belong to this community',
      );
    }

    const membership = await db.membership.findUnique({
      where: {
        userId_communityId: {
          userId,
          communityId: customEmoji.communityId,
        },
      },
    });
    if (!membership) {
      throw new BadRequestException('You are not a member of this community');
    }
  }

  /**
   * Find a message by ID or throw NotFoundException
   */
  private async findMessageOrThrow(
    messageId: string,
    db: Pick<ReactionDb, 'message'> = this.databaseService,
  ): Promise<Message> {
    const message = await db.message.findUnique({
      where: { id: messageId },
    });

    if (!message) {
      throw new NotFoundException(`Message ${messageId} not found`);
    }

    return message;
  }

  /**
   * Find a message with reactions or throw NotFoundException
   */
  private async findMessageWithReactionsOrThrow(
    messageId: string,
  ): Promise<MessageWithReactions> {
    const message = await this.databaseService.message.findUnique({
      where: { id: messageId },
      include: { reactions: true },
    });

    if (!message) {
      throw new NotFoundException(`Message ${messageId} not found`);
    }

    return message;
  }
}
