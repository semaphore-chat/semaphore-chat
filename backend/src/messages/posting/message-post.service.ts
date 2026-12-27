import {
  BadRequestException,
  ForbiddenException,
  HttpException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { Prisma, RbacActions } from '@prisma/client';
import { e2ee, ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import {
  lockChannel,
  lockDirectMessageGroupShared,
  lockParentMessage,
  lockSlowmodeSender,
  lockUserShared,
} from '@/channels/channel-lock.util';
import {
  assertFilesAttachable,
  assertNoEncryptedAttachments,
  assertSealedFilesAttachable,
} from '@/common/utils/attachable-files.utils';
import {
  assertFilesStillLive,
  assertSealedAttachmentsLive,
  POST_TRANSACTION,
} from '@/common/utils/file-release.utils';
import { toWireMessage } from '@/common/utils/message-wire.utils';
import { isPrismaError } from '@/common/utils/prisma.utils';
import { RoomName } from '@/common/utils/room-name.util';
import { assertNotBlockedInDm } from '@/common/utils/user-block.utils';
import { DatabaseService } from '@/database/database.service';
import {
  chatEncryptedException,
  chatNotEncryptedException,
  peopleNotReadyException,
} from '@/e2ee/e2ee-chat.errors';
import { isDmEncrypted } from '@/e2ee/e2ee-dm.util';
import { ModerationService } from '@/moderation/moderation.service';
import { NotificationsService } from '@/notifications/notifications.service';
import { ReadReceiptsService } from '@/read-receipts/read-receipts.service';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { PermissionsService } from '@/roles/permissions.service';
import { WebsocketService } from '@/websocket/websocket.service';
import type { MessageDto } from '../dto/message-response.dto';
import { MessageDispatchService } from '../message-dispatch.service';
import {
  findSentMessage,
  isMessageIdCollision,
  isNonceCollision,
} from '../message-nonce';
import { toMessageDto } from '../message.mapper';
import { prepareContent } from './message-content';
import { addToThread, insertMessage } from './message-insert';
import { targetInvalid } from './post-from-dto';
import {
  assertSealedKeyCurrent,
  isSealedSignatureGood,
  readSealedId,
  readSealedMessage,
  sealedIdTaken,
  type SealedMessage,
} from './sealed-content';
import type {
  MessagePost,
  NewMessageRow,
  Place,
  PostTarget,
  PreparedContent,
} from './post.types';

/** What the write's transaction ends with. */
interface Written {
  message: MessageDto;
  /** Stored by an earlier send with this nonce, not by this one. */
  alreadySent: boolean;
}

/**
 * The message a reply hangs from. Throws if it can't take one: it is gone or
 * moderator-removed, or is a reply itself.
 */
export async function findThreadParent(
  db: DatabaseService,
  parentMessageId: string,
) {
  const parent = await db.message.findUnique({
    where: { id: parentMessageId },
  });

  // A moderator-removed message takes no new replies or subscribers
  if (!parent || parent.deletedAt) {
    throw new NotFoundException('Parent message not found');
  }

  // Prevent nested threads - can't reply to a thread reply
  if (parent.parentMessageId) {
    throw new BadRequestException('Cannot create nested threads');
  }

  return parent;
}

/**
 * Every message posted while the app runs goes through here, on any transport:
 * the checks, the write and what follows it. Callers authenticate the sender
 * (guards, a webhook's token) and report a failure.
 */
@Injectable()
export class MessagePostService {
  private readonly logger = new Logger(MessagePostService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly permissionsService: PermissionsService,
    private readonly channelAccessService: ChannelAccessService,
    private readonly moderationService: ModerationService,
    private readonly readReceiptsService: ReadReceiptsService,
    private readonly notificationsService: NotificationsService,
    private readonly websocketService: WebsocketService,
    private readonly messageDispatchService: MessageDispatchService,
  ) {}

  /**
   * Writes and announces a message. A retry with the same clientNonce gets the
   * message the first send created, and nothing is announced twice.
   */
  async post(request: MessagePost): Promise<MessageDto> {
    const { post, sealed } = withSealedNonce(request);
    const place = await this.resolvePlace(post);

    const sent = await this.findSent(post, place);
    if (sent) return sent;

    let message: MessageDto;
    try {
      await this.assertMayPost(post, place);
      const written = sealed
        ? await this.writeSealed(post, place, sealed)
        : await this.write(post, place);
      // A concurrent send with this nonce stored it, and announces it
      if (written.alreadySent) return written.message;
      message = written.message;
    } catch (error) {
      // A concurrent send with this nonce may be why: it takes the place in
      // slow mode, and the nonce itself
      const raced = await this.findSent(post, place).catch((lookup) => {
        throw lookup instanceof HttpException ? lookup : error;
      });
      if (!raced) {
        // The id is taken by a message this send's nonce doesn't find
        if (sealed && isMessageIdCollision(error)) throw sealedIdTaken();
        throw error;
      }
      // Not a twin's doing as far as we can tell: the stored message may be
      // this send's own, which nobody has announced
      if (!(error instanceof HttpException) && !isNonceCollision(error)) {
        const { name, code } = error as { name?: string; code?: string };
        // No error message: a database error can quote the message's text
        this.logger.error(
          `Send of message ${raced.id} failed (${[name, code].filter(Boolean).join(' ')}) but it is stored; not announced`,
        );
      }
      return raced;
    }

    // The message is written: nothing from here on may fail the send
    try {
      await this.announce(post, place, message);
    } catch (error) {
      this.logger.error(`Failed to announce message ${message.id}`, error);
    }
    return message;
  }

  /** Where the message goes; for a DM, only if the sender is a member. */
  private async resolvePlace({ to, by }: MessagePost): Promise<Place> {
    const place = await this.placeOf(to);

    // Only the group's current members may post in a DM, whatever their
    // instance role: RbacGuard lets an instance owner through, and a DM isn't
    // theirs to read or write
    if (place.directMessageGroupId && 'userId' in by) {
      const member =
        await this.databaseService.directMessageGroupMember.findFirst({
          where: { groupId: place.directMessageGroupId, userId: by.userId },
          select: { id: true },
        });
      if (!member) {
        throw new ForbiddenException('You are not a member of this DM group', {
          description: 'Forbidden',
          errorCode: ErrorCode.FORBIDDEN,
        });
      }
    }
    return place;
  }

  private async placeOf(to: PostTarget): Promise<Place> {
    if ('parentMessageId' in to) {
      const parent = await findThreadParent(
        this.databaseService,
        to.parentMessageId,
      );
      return {
        channelId: parent.channelId,
        directMessageGroupId: parent.directMessageGroupId,
        parent: { id: parent.id, authorId: parent.authorId },
      };
    }
    return {
      channelId: 'channelId' in to ? to.channelId : null,
      directMessageGroupId:
        'directMessageGroupId' in to ? to.directMessageGroupId : null,
      parent: null,
    };
  }

  private async findSent(
    { by, clientNonce }: MessagePost,
    place: Place,
    db: Prisma.TransactionClient = this.databaseService,
  ): Promise<MessageDto | null> {
    if (!('userId' in by)) return null;
    const sent = await findSentMessage(db, by.userId, clientNonce, {
      channelId: place.channelId,
      directMessageGroupId: place.directMessageGroupId,
      parentMessageId: place.parent?.id,
    });
    return sent && toMessageDto(sent);
  }

  /**
   * Whether the sender may post this here now. The order is the order of the
   * refusals a client sees. A webhook has no sender to check.
   */
  private async assertMayPost(
    { by, content, namesTwoTargets }: MessagePost,
    place: Place,
  ): Promise<void> {
    if (!('userId' in by)) {
      if (content.kind === 'readable') {
        await assertNoEncryptedAttachments(
          this.databaseService,
          content.attachments,
        );
      }
      return;
    }
    const { userId } = by;
    const { channelId, directMessageGroupId } = place;
    const { replyToId, attachments, pendingAttachments } = content;

    if (channelId) {
      await this.assertNotTimedOut(channelId, userId);
      // RbacGuard checks this too, but not every caller has a guard
      const allowed = await this.permissionsService.userHasChannelActions(
        userId,
        channelId,
        [RbacActions.CREATE_MESSAGE],
      );
      if (!allowed) throw new ForbiddenException('Forbidden resource');
      const seconds = await this.slowmodeSeconds(channelId);
      await this.assertNotInSlowmode(channelId, userId, seconds);
    }

    // A message lives in exactly one place. Callers authorize one target, so
    // a second one would go without any check.
    if (namesTwoTargets) throw targetInvalid();

    // Block between the two people in a 1:1 DM: no new messages, either way
    if (directMessageGroupId) {
      await assertNotBlockedInDm(
        this.databaseService,
        userId,
        directMessageGroupId,
      );
    }

    if (replyToId) await this.assertQuotable(replyToId, place);

    // Attaching files (now or via pendingAttachments) needs ATTACH_FILES
    if (
      channelId &&
      (attachments.length > 0 || (pendingAttachments ?? 0) > 0)
    ) {
      await this.permissionsService.assertCanAttachFiles(userId, channelId);
    }
    if (content.kind === 'sealed') {
      await assertSealedFilesAttachable(
        this.databaseService,
        userId,
        attachments,
      );
    } else {
      await assertFilesAttachable(this.databaseService, userId, attachments);
    }
  }

  private async assertNotTimedOut(channelId: string, userId: string) {
    const communityId =
      await this.moderationService.getCommunityIdFromChannel(channelId);
    const { isTimedOut, expiresAt } =
      await this.moderationService.isUserTimedOut(communityId, userId);
    if (isTimedOut) {
      const remainingMs = expiresAt ? expiresAt.getTime() - Date.now() : 0;
      throw new ForbiddenException({
        statusCode: 403,
        message: `You are timed out in this community. Time remaining: ${Math.ceil(remainingMs / 1000)} seconds`,
        error: 'Forbidden',
        errorCode: ErrorCode.TIMED_OUT,
        retryAfterMs: Math.max(remainingMs, 0),
      });
    }
  }

  private async assertNotInSlowmode(
    channelId: string,
    userId: string,
    seconds: number,
    db: Prisma.TransactionClient = this.databaseService,
  ) {
    if (!seconds) return; // No slowmode enabled

    // Find user's last message in this channel
    const lastMessage = await db.message.findFirst({
      where: {
        channelId,
        authorId: userId,
      },
      orderBy: { sentAt: 'desc' },
      select: { sentAt: true },
    });

    if (!lastMessage) {
      return; // No previous messages, user can send
    }

    const timeSinceLastMessage =
      (Date.now() - lastMessage.sentAt.getTime()) / 1000;
    const remainingSeconds = Math.ceil(seconds - timeSinceLastMessage);

    if (remainingSeconds > 0) {
      throw new ForbiddenException({
        statusCode: 403,
        message: `Slowmode is enabled. Please wait ${remainingSeconds} seconds before sending another message.`,
        error: 'Forbidden',
        errorCode: ErrorCode.SLOWMODE,
        retryAfterMs: remainingSeconds * 1000,
      });
    }
  }

  /** The channel's slow mode interval, or 0 if it has none. */
  private async slowmodeSeconds(
    channelId: string,
    db: Prisma.TransactionClient = this.databaseService,
  ): Promise<number> {
    const channel = await db.channel.findUnique({
      where: { id: channelId },
      select: { slowmodeSeconds: true },
    });
    return Math.max(channel?.slowmodeSeconds ?? 0, 0);
  }

  /**
   * In a channel with slow mode, checks it together with the write: waits for
   * the sender's other posts to the channel to commit, then checks again. Takes
   * the transaction's first lock. Under READ COMMITTED the reads that follow
   * see what those posts committed.
   * @returns The message a send with this nonce stored meanwhile, if any
   */
  private async recheckSlowmode(
    tx: Prisma.TransactionClient,
    post: MessagePost,
    place: Place,
  ): Promise<MessageDto | null> {
    const { by } = post;
    const { channelId } = place;
    if (!('userId' in by) || !channelId) return null;
    if (!(await this.slowmodeSeconds(channelId, tx))) return null;

    await lockSlowmodeSender(tx, channelId, by.userId);
    // A retry gets its message, never a slow mode refusal
    const sent = await this.findSent(post, place, tx);
    if (sent) return sent;
    // Read again: an admin may have changed it during the wait
    const seconds = await this.slowmodeSeconds(channelId, tx);
    await this.assertNotInSlowmode(channelId, by.userId, seconds, tx);
    return null;
  }

  /** A quoted message must be in the same channel or DM group. */
  private async assertQuotable(replyToId: string, place: Place) {
    const quoted = await this.databaseService.message.findUnique({
      where: { id: replyToId },
      select: { channelId: true, directMessageGroupId: true },
    });
    if (!quoted) throw quoteNotFound();
    const sameContext =
      (place.channelId && quoted.channelId === place.channelId) ||
      (place.directMessageGroupId &&
        quoted.directMessageGroupId === place.directMessageGroupId);
    if (!sameContext) {
      throw new ForbiddenException(
        'Cannot quote a message from a different channel',
        {
          description: 'Forbidden',
          errorCode: ErrorCode.QUOTE_OTHER_CONTEXT,
        },
      );
    }
  }

  /** Stores an encrypted message. Nothing of its content is read. */
  private async writeSealed(
    post: MessagePost,
    place: Place,
    sealed: SealedMessage,
  ): Promise<Written> {
    const dmId = place.directMessageGroupId;
    // Only a DM's own timeline takes one: no channel, no thread
    if (!('userId' in post.by) || !dmId) throw chatNotEncryptedException();
    if (place.parent) {
      throw new BadRequestException('Encrypted chats have no thread replies');
    }
    const authorId = post.by.userId;
    const message = readSealedMessage(sealed, dmId, authorId);
    const signatureGood = await isSealedSignatureGood(
      this.databaseService,
      authorId,
      message,
    );
    try {
      return await this.databaseService.$transaction(
        (tx) =>
          this.insert(tx, post, place, { message, signatureGood, sealed }),
        POST_TRANSACTION,
      );
    } catch (error) {
      // What the message refers to was deleted meanwhile
      if (isPrismaError(error, 'P2003')) {
        await this.assertTargetsExist(post, place);
      }
      throw error;
    }
  }

  /** Prepares the content and writes it, with everything that goes with it. */
  private async write(post: MessagePost, place: Place): Promise<Written> {
    const { content: readable } = post;
    if (readable.kind !== 'readable') throw new Error('Not readable content');
    const prepare = () =>
      prepareContent(
        {
          db: this.databaseService,
          canViewChannel: (userId, channelId) =>
            this.channelAccessService.canViewChannel(userId, channelId),
        },
        readable,
        place,
        post.by,
      );

    for (let attempt = 1; ; attempt++) {
      const content = await prepare();
      try {
        return await this.databaseService.$transaction(
          (tx) => this.insert(tx, post, place, content),
          POST_TRANSACTION,
        );
      } catch (error) {
        if (!isPrismaError(error, 'P2003')) throw error;
        // What the message goes into or refers to was deleted meanwhile
        await this.assertTargetsExist(post, place);
        // Or something it mentions: preparing again stores that as text
        if (attempt > 1) throw error;
      }
    }
  }

  /** Locks in the order of channel-lock.util, then the rows. */
  private async insert(
    tx: Prisma.TransactionClient,
    post: MessagePost,
    place: Place,
    prepared: PreparedContent | SealedInsert,
  ): Promise<Written> {
    const sent = await this.recheckSlowmode(tx, post, place);
    if (sent) return { message: sent, alreadySent: true };

    const { by, content, clientNonce } = post;
    const { channelId, directMessageGroupId, parent } = place;
    const authorId = 'userId' in by ? by.userId : null;

    const placeExists = channelId
      ? await lockChannel(tx, channelId, 'KEY SHARE')
      : !directMessageGroupId ||
        (await lockDirectMessageGroupShared(tx, directMessageGroupId));
    if (!placeExists) {
      // A thread's parent went with its channel or group
      if (parent) throw new NotFoundException('Parent message not found');
      throw new NotFoundException(
        channelId ? 'Channel not found' : 'DM group not found',
      );
    }

    const sealed = 'sealed' in prepared ? prepared : null;
    const spans = 'sealed' in prepared ? [] : prepared.spans;
    // Read after the DM lock, which storing a record waits for
    if (
      !sealed &&
      directMessageGroupId &&
      (await isDmEncrypted(tx, directMessageGroupId))
    ) {
      throw chatEncryptedException();
    }
    const memberIds = sealed
      ? (
          await tx.directMessageGroupMember.findMany({
            where: { groupId: directMessageGroupId! },
            select: { userId: true },
          })
        ).map((member) => member.userId)
      : [];

    // In id order, as a role change locks the owners' rows
    // Those the spans mention too: the insert would lock them after the parent
    const userIds = new Set([
      authorId,
      parent?.authorId ?? null,
      ...spans.map((span) => span.userId),
      // A sealed message depends on both people's lists
      ...memberIds,
    ]);
    let parentAuthorId: string | null = null;
    for (const userId of [...userIds].filter((id) => id !== null).sort()) {
      if (!(await lockUserShared(tx, userId))) {
        // An encrypted chat with an account that is gone can't be written
        if (userId !== authorId && memberIds.includes(userId)) {
          throw peopleNotReadyException([]);
        }
        // The answer a sender gets whose account went a step earlier. A
        // mentioned user who is gone fails the insert, and is retried as text.
        if (userId === authorId) {
          throw new ForbiddenException('Forbidden resource');
        }
      } else if (userId === parent?.authorId && userId !== authorId) {
        parentAuthorId = userId;
      }
    }

    if (parent && !(await lockParentMessage(tx, parent.id))) {
      throw new NotFoundException('Parent message not found');
    }

    let row: Pick<
      NewMessageRow,
      | 'spans'
      | 'attachments'
      | 'searchText'
      | 'id'
      | 'sealed'
      | 'sealedKeyRef'
      | 'sealedRevision'
    >;
    if (sealed) {
      await assertSealedKeyCurrent(tx, {
        dmId: directMessageGroupId!,
        memberIds,
        authorId: authorId!,
        sessionId: 'userId' in by ? by.sessionId : undefined,
        message: sealed.message,
        signatureGood: sealed.signatureGood,
      });
      row = {
        id: sealed.sealed.id,
        sealed: Uint8Array.from(sealed.message.bytes),
        sealedKeyRef: Uint8Array.from(sealed.message.keyRef),
        sealedRevision: sealed.message.revision,
        spans: [],
        attachments: content.kind === 'sealed' ? content.attachments : [],
      };
    } else {
      row = prepared as PreparedContent;
    }

    const message = await insertMessage(tx, {
      ...row,
      authorId,
      webhookId: 'webhookId' in by ? by.webhookId : undefined,
      channelId,
      directMessageGroupId,
      parentMessageId: parent?.id ?? null,
      replyToId: content.replyToId,
      pendingAttachments: content.pendingAttachments,
      clientNonce,
      sentAt: new Date(),
    });
    // Only a user replies
    if (parent && authorId) {
      await addToThread(tx, {
        parentMessageId: parent.id,
        authorId,
        parentAuthorId,
      });
    }

    // Last: files are locked after messages (channel-lock.util)
    if (row.attachments.length > 0) {
      if (sealed) {
        await assertSealedAttachmentsLive(
          tx,
          sealed.sealed.id,
          authorId!,
          row.attachments,
        );
      } else {
        await assertFilesStillLive(tx, row.attachments);
      }
    }

    return { message, alreadySent: false };
  }

  /** 404 for whichever of a message's targets no longer exists. */
  private async assertTargetsExist(
    { by, content }: MessagePost,
    { channelId, directMessageGroupId, parent }: Place,
  ) {
    const db = this.databaseService;
    const byId = (id: string) => ({ where: { id }, select: { id: true } });
    if (channelId && !(await db.channel.findUnique(byId(channelId)))) {
      throw new NotFoundException('Channel not found');
    }
    if (
      directMessageGroupId &&
      !(await db.directMessageGroup.findUnique(byId(directMessageGroupId)))
    ) {
      throw new NotFoundException('DM group not found');
    }
    if (parent && !(await db.message.findUnique(byId(parent.id)))) {
      throw new NotFoundException('Parent message not found');
    }
    if (
      content.replyToId &&
      !(await db.message.findUnique(byId(content.replyToId)))
    ) {
      throw quoteNotFound();
    }
    if (
      'webhookId' in by &&
      !(await db.webhook.findUnique(byId(by.webhookId)))
    ) {
      throw new NotFoundException('Webhook not found');
    }
  }

  /** Read mark for the sender, the broadcast, the queued jobs. */
  private async announce(
    { by, linkPreviews = true }: MessagePost,
    place: Place,
    message: MessageDto,
  ): Promise<void> {
    if (place.parent) {
      await this.announceReply(place, place.parent.id, message);
      return;
    }

    if ('userId' in by) this.markReadForSender(by.userId, message.id, place);

    await this.messageDispatchService.dispatch(message, {
      ...(place.directMessageGroupId
        ? {
            room: RoomName.dmGroup(place.directMessageGroupId),
            event: ServerEvents.NEW_DM,
          }
        : { room: place.channelId!, event: ServerEvents.NEW_MESSAGE }),
      // A notification needs an author
      notifications: 'userId' in by,
      // The server can't read an encrypted message's addresses
      linkPreviews: linkPreviews && !message.sealed,
    });
  }

  /** A reply isn't marked read: unread counts skip replies. */
  private async announceReply(
    { channelId, directMessageGroupId }: Place,
    parentMessageId: string,
    reply: MessageDto,
  ): Promise<void> {
    const roomId = directMessageGroupId
      ? RoomName.dmGroup(directMessageGroupId)
      : channelId;

    if (roomId) {
      // The parent's badge. Null: the parent, and the reply with it, is gone.
      const counts = await this.databaseService.message
        .findUnique({
          where: { id: parentMessageId },
          select: { replyCount: true, lastReplyAt: true },
        })
        .catch((error) => {
          this.logger.error(
            `Failed to read the reply count of ${parentMessageId}`,
            error,
          );
          return undefined;
        });

      if (counts !== null) {
        this.websocketService.sendToRoom(
          roomId,
          ServerEvents.NEW_THREAD_REPLY,
          { reply: toWireMessage(reply), parentMessageId },
        );
      }
      if (counts) {
        this.websocketService.sendToRoom(
          roomId,
          ServerEvents.THREAD_REPLY_COUNT_UPDATED,
          {
            parentMessageId,
            replyCount: counts.replyCount,
            lastReplyAt: counts.lastReplyAt?.toISOString() ?? null,
            channelId,
            directMessageGroupId,
          },
        );
      }
    }

    // Mentions, subscribers and link previews: the same queues as any message
    this.messageDispatchService.queueSideEffects(reply, {
      room: roomId ?? '',
      notifications: true,
      linkPreviews: roomId !== null,
    });
  }

  /** Not awaited: a failed receipt must not fail or delay the send. */
  private markReadForSender(
    userId: string,
    lastReadMessageId: string,
    { channelId, directMessageGroupId }: Place,
  ) {
    this.readReceiptsService
      .markAsRead(userId, {
        lastReadMessageId,
        ...(directMessageGroupId
          ? { directMessageGroupId }
          : { channelId: channelId! }),
      })
      .then(async (receipt) => {
        this.websocketService.sendToRoom(
          RoomName.user(userId),
          ServerEvents.READ_RECEIPT_UPDATED,
          {
            channelId: receipt.channelId,
            directMessageGroupId: receipt.directMessageGroupId,
            lastReadMessageId: receipt.lastReadMessageId,
            lastReadAt: receipt.lastReadAt.toISOString(),
          },
        );
        // The mentions up to there were passed over, as with marking read
        await this.notificationsService.markContextNotificationsAsRead(
          userId,
          receipt,
        );
      })
      .catch((error) =>
        this.logger.error('Failed to auto-mark message as read', error),
      );
  }
}

/** A sealed message as `write` hands it to `insert`. */
interface SealedInsert {
  sealed: SealedMessage;
  message: e2ee.Unopened;
  signatureGood: boolean;
}

/** An encrypted message's id is also the clientNonce of its send. */
function withSealedNonce(post: MessagePost): {
  post: MessagePost;
  sealed: SealedMessage | null;
} {
  if (post.content.kind !== 'sealed') return { post, sealed: null };
  const sealed = readSealedId(post.content.bytes);
  if (post.clientNonce && post.clientNonce.toLowerCase() !== sealed.id) {
    throw new BadRequestException(
      'The clientNonce of an encrypted message is its id',
      { description: 'Bad Request', errorCode: ErrorCode.VALIDATION_FAILED },
    );
  }
  return { post: { ...post, clientNonce: sealed.id }, sealed };
}

const quoteNotFound = () =>
  new NotFoundException('Quoted message not found', {
    description: 'Not Found',
    errorCode: ErrorCode.QUOTE_NOT_FOUND,
  });
