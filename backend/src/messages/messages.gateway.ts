import { RequiredActions } from '@/auth/rbac-action.decorator';
import {
  RbacResource,
  RbacResourceType,
  ResourceIdSource,
} from '@/auth/rbac-resource.decorator';
import { RbacGuard } from '@/auth/rbac.guard';
import { Logger, UseFilters, UseGuards } from '@nestjs/common';
import {
  ConnectedSocket,
  MessageBody,
  OnGatewayConnection,
  OnGatewayDisconnect,
  OnGatewayInit,
  SubscribeMessage,
  WebSocketGateway,
  WebSocketServer,
} from '@nestjs/websockets';
import { WsLoggingExceptionFilter } from '@/websocket/ws-exception.filter';
import { RbacActions } from '@prisma/client';
import { MessagesService } from './messages.service';
import { ReactionsService } from './reactions.service';
import { CreateMessageDto } from './dto/create-message.dto';
import { AddReactionDto } from './dto/add-reaction.dto';
import { RemoveReactionDto } from './dto/remove-reaction.dto';
import { TypingEventDto } from './dto/typing-event.dto';
import { Server, Socket } from 'socket.io';
import { ClientEvents, SendAck, ServerEvents } from '@semaphore-chat/shared';
import { sendSuccessAck } from '@/websocket/send-ack';
import { WebsocketService } from '@/websocket/websocket.service';
import { WsJwtAuthGuard } from '@/auth/ws-jwt-auth.guard';
import { WsThrottleGuard } from '@/auth/ws-throttle.guard';
import { getSocketAuth, getSocketUserId } from '@/common/utils/socket.utils';
import { groupReactions } from '@/common/utils/reactions.utils';
import { RoomName } from '@/common/utils/room-name.util';
import { isUUID } from 'class-validator';
import { MessagePostService } from './posting/message-post.service';
import { channelPost, directMessagePost } from './posting/post-from-dto';
import { toWirePayload } from '@/websocket/websocket-wire.util';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';

@UseFilters(WsLoggingExceptionFilter)
@WebSocketGateway({
  cors: {
    origin: process.env.CORS_ORIGIN?.split(',') || ['http://localhost:5173'],
    credentials: true,
  },
  transports: ['websocket'],
  pingTimeout: 60000,
  pingInterval: 25000,
})
@UseGuards(WsThrottleGuard, WsJwtAuthGuard, RbacGuard)
export class MessagesGateway
  implements OnGatewayInit, OnGatewayConnection, OnGatewayDisconnect
{
  @WebSocketServer()
  server: Server;

  private readonly logger = new Logger(MessagesGateway.name);

  constructor(
    private readonly messagesService: MessagesService,
    private readonly reactionsService: ReactionsService,
    private readonly websocketService: WebsocketService,
    private readonly messagePostService: MessagePostService,
  ) {}

  // eslint-disable-next-line @typescript-eslint/no-unused-vars
  afterInit(_server: Server) {
    this.logger.log('MessagesGateway initialized');
  }

  handleConnection(client: Socket) {
    this.logger.debug(`Client connected to MessagesGateway: ${client.id}`);
  }

  handleDisconnect(client: Socket) {
    this.logger.debug(`Client disconnected from MessagesGateway: ${client.id}`);
  }

  @SubscribeMessage(ClientEvents.SEND_MESSAGE)
  @RequiredActions(RbacActions.CREATE_MESSAGE)
  @RbacResource({
    type: RbacResourceType.CHANNEL,
    idKey: 'channelId',
    source: ResourceIdSource.PAYLOAD,
  })
  async handleMessage(
    @MessageBody() payload: CreateMessageDto,
    @ConnectedSocket() client: Socket,
  ): Promise<string | SendAck> {
    const userId = getSocketUserId(client);
    const message = await this.messagePostService.post(
      channelPost(userId, payload, getSocketAuth(client)?.sid),
    );
    return sendSuccessAck(client, message.id);
  }

  @SubscribeMessage(ClientEvents.SEND_DM)
  @RequiredActions(RbacActions.CREATE_MESSAGE)
  @RbacResource({
    type: RbacResourceType.DM_GROUP,
    idKey: 'directMessageGroupId',
    source: ResourceIdSource.PAYLOAD,
  })
  async handleDirectMessageWithRBAC(
    @MessageBody() payload: CreateMessageDto,
    @ConnectedSocket() client: Socket,
  ): Promise<string | SendAck> {
    const userId = getSocketUserId(client);
    const message = await this.messagePostService.post(
      directMessagePost(userId, payload, getSocketAuth(client)?.sid),
    );
    return sendSuccessAck(client, message.id);
  }

  @SubscribeMessage(ClientEvents.ADD_REACTION)
  @RequiredActions(RbacActions.CREATE_REACTION)
  @RbacResource({
    type: RbacResourceType.MESSAGE,
    idKey: 'messageId',
    source: ResourceIdSource.PAYLOAD,
  })
  async handleAddReaction(
    @MessageBody() payload: AddReactionDto,
    @ConnectedSocket() client: Socket,
  ): Promise<void> {
    const userId = getSocketUserId(client);
    const result = await this.reactionsService.addReaction(
      payload.messageId,
      payload.emoji,
      userId,
    );

    // Broadcast to all users in the channel/DM
    const roomId = result.directMessageGroupId
      ? RoomName.dmGroup(result.directMessageGroupId)
      : result.channelId;
    if (roomId) {
      const grouped = groupReactions(result.reactions);
      const reaction = grouped.find((r) => r.emoji === payload.emoji);
      this.websocketService.sendToRoom(roomId, ServerEvents.REACTION_ADDED, {
        messageId: result.id,
        // Non-null: payload.emoji was just added into result.reactions
        // above, so groupReactions() output must contain a matching group.
        reaction: reaction!,
        channelId: result.channelId ?? null,
        directMessageGroupId: result.directMessageGroupId ?? null,
        parentMessageId: result.parentMessageId ?? null,
      });
    }
  }

  @SubscribeMessage(ClientEvents.REMOVE_REACTION)
  @RequiredActions(RbacActions.DELETE_REACTION)
  @RbacResource({
    type: RbacResourceType.MESSAGE,
    idKey: 'messageId',
    source: ResourceIdSource.PAYLOAD,
  })
  async handleRemoveReaction(
    @MessageBody() payload: RemoveReactionDto,
    @ConnectedSocket() client: Socket,
  ): Promise<void> {
    const userId = getSocketUserId(client);
    const result = await this.reactionsService.removeReaction(
      payload.messageId,
      payload.emoji,
      userId,
    );

    // Broadcast to all users in the channel/DM
    const roomId = result.directMessageGroupId
      ? RoomName.dmGroup(result.directMessageGroupId)
      : result.channelId;
    if (roomId) {
      this.websocketService.sendToRoom(roomId, ServerEvents.REACTION_REMOVED, {
        messageId: result.id,
        emoji: payload.emoji,
        reactions: groupReactions(result.reactions),
        channelId: result.channelId ?? null,
        directMessageGroupId: result.directMessageGroupId ?? null,
        parentMessageId: result.parentMessageId ?? null,
      });
    }
  }

  @SubscribeMessage(ClientEvents.TYPING_START)
  @CheckedElsewhere('the socket must already be in the room')
  handleTypingStart(
    @MessageBody() payload: TypingEventDto,
    @ConnectedSocket() client: Socket,
  ): void {
    const userId = getSocketUserId(client);
    const target = this.typingTarget(payload);
    if (!target) return;
    const { roomId, ids } = target;

    // Only allow typing in rooms the socket has joined (prevents channel probing)
    if (!client.rooms.has(roomId)) return;

    // Broadcast to room, excluding sender. This bypasses WebsocketService
    // (client.to().emit() excludes the sender; sendToRoom() would include
    // them) so it still traverses the Redis adapter directly — normalize
    // to wire form here too. Fixes #440.
    client.to(roomId).emit(
      ServerEvents.USER_TYPING,
      toWirePayload({
        userId,
        ...ids,
        isTyping: true,
      }),
    );
  }

  @SubscribeMessage(ClientEvents.TYPING_STOP)
  @CheckedElsewhere('the socket must already be in the room')
  handleTypingStop(
    @MessageBody() payload: TypingEventDto,
    @ConnectedSocket() client: Socket,
  ): void {
    const userId = getSocketUserId(client);
    const target = this.typingTarget(payload);
    if (!target) return;
    const { roomId, ids } = target;

    // Only allow typing in rooms the socket has joined (prevents channel probing)
    if (!client.rooms.has(roomId)) return;

    // See the isTyping: true branch above for why this bypasses
    // WebsocketService and normalizes directly. Fixes #440.
    client.to(roomId).emit(
      ServerEvents.USER_TYPING,
      toWirePayload({
        userId,
        ...ids,
        isTyping: false,
      }),
    );
  }

  /** The one conversation a typing event names; only that id is passed on. */
  private typingTarget({ channelId, directMessageGroupId }: TypingEventDto) {
    if (channelId != null && directMessageGroupId != null) return null;
    if (directMessageGroupId && isUUID(directMessageGroupId)) {
      return {
        roomId: RoomName.dmGroup(directMessageGroupId),
        ids: { directMessageGroupId },
      };
    }
    // A channel's room is its bare id
    if (channelId && isUUID(channelId)) {
      return { roomId: channelId, ids: { channelId } };
    }
    return null;
  }
}
