import {
  Controller,
  Get,
  Post,
  Body,
  UseGuards,
  Req,
  Query,
  HttpCode,
  Param,
  ParseUUIDPipe,
} from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { ReadReceiptsService } from './read-receipts.service';
import { MarkAsReadDto } from './dto/mark-as-read.dto';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { AuthenticatedRequest } from '@/types';
import { RbacGuard } from '@/auth/rbac.guard';
import { RequiredActions } from '@/auth/rbac-action.decorator';
import { RbacActions } from '@prisma/client';
import {
  RbacResource,
  RbacResourceType,
  ResourceIdSource,
} from '@/auth/rbac-resource.decorator';

import { OptionalParseUUIDPipe } from '@/common/pipes/optional-parse-uuid.pipe';
import {
  ReadReceiptDto,
  UnreadCountDto,
  LastReadResponseDto,
  MessageReaderDto,
  DmPeerReadDto,
  ChannelReadPositionDto,
} from './dto/read-receipts-response.dto';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';

@Controller('read-receipts')
@UseGuards(JwtAuthGuard, RbacGuard)
export class ReadReceiptsController {
  constructor(private readonly readReceiptsService: ReadReceiptsService) {}

  /**
   * Mark messages as read up to a specific message
   * POST /read-receipts/mark-read
   */
  @Post('mark-read')
  @HttpCode(200)
  @ApiOkResponse({ type: ReadReceiptDto })
  @CheckedElsewhere('the service checks access to the channel or DM')
  async markAsRead(
    @Req() req: AuthenticatedRequest,
    @Body() markAsReadDto: MarkAsReadDto,
  ): Promise<ReadReceiptDto> {
    return this.readReceiptsService.markReadAndAnnounce(
      req.user,
      markAsReadDto,
    );
  }

  /**
   * Mark every channel of a community the user can see as read, up to each
   * channel's newest message. Returns the read positions that moved.
   * POST /read-receipts/communities/:communityId/mark-read
   */
  @Post('communities/:communityId/mark-read')
  @HttpCode(200)
  @RequiredActions(RbacActions.READ_CHANNEL)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  @ApiOkResponse({ type: [ChannelReadPositionDto] })
  async markCommunityAsRead(
    @Req() req: AuthenticatedRequest,
    @Param('communityId', ParseUUIDPipe) communityId: string,
  ): Promise<ChannelReadPositionDto[]> {
    return this.readReceiptsService.markCommunityReadAndAnnounce(
      req.user.id,
      communityId,
    );
  }

  /**
   * Get all unread counts for the current user
   * GET /read-receipts/unread-counts
   */
  @Get('unread-counts')
  @ApiOkResponse({ type: [UnreadCountDto] })
  @CheckedElsewhere('own channels and DMs only')
  async getUnreadCounts(
    @Req() req: AuthenticatedRequest,
  ): Promise<UnreadCountDto[]> {
    return this.readReceiptsService.getUnreadCounts(req.user.id);
  }

  /**
   * Get unread count for a specific channel or DM group
   * GET /read-receipts/unread-count?channelId=xxx or ?directMessageGroupId=xxx
   */
  @Get('unread-count')
  @ApiOkResponse({ type: UnreadCountDto })
  @CheckedElsewhere('the service checks access to the channel or DM')
  async getUnreadCount(
    @Req() req: AuthenticatedRequest,
    @Query('channelId', OptionalParseUUIDPipe) channelId?: string,
    @Query('directMessageGroupId', OptionalParseUUIDPipe)
    directMessageGroupId?: string,
  ): Promise<UnreadCountDto> {
    return this.readReceiptsService.getUnreadCount(
      req.user.id,
      channelId,
      directMessageGroupId,
    );
  }

  /**
   * Get the last read message ID for a specific channel or DM group
   * GET /read-receipts/last-read?channelId=xxx or ?directMessageGroupId=xxx
   */
  @Get('last-read')
  @ApiOkResponse({ type: LastReadResponseDto })
  @CheckedElsewhere('the service checks access to the channel or DM')
  async getLastReadMessageId(
    @Req() req: AuthenticatedRequest,
    @Query('channelId', OptionalParseUUIDPipe) channelId?: string,
    @Query('directMessageGroupId', OptionalParseUUIDPipe)
    directMessageGroupId?: string,
  ): Promise<LastReadResponseDto> {
    const lastReadMessageId =
      await this.readReceiptsService.getLastReadMessageId(
        req.user.id,
        channelId,
        directMessageGroupId,
      );

    return { lastReadMessageId };
  }

  /**
   * Get peer read watermarks for a DM group (excludes requesting user).
   * GET /read-receipts/dm-peer-reads/:directMessageGroupId
   */
  @Get('dm-peer-reads/:directMessageGroupId')
  @ApiOkResponse({ type: [DmPeerReadDto] })
  @CheckedElsewhere('the service checks DM membership')
  async getDmPeerReads(
    @Req() req: AuthenticatedRequest,
    @Param('directMessageGroupId', ParseUUIDPipe)
    directMessageGroupId: string,
  ): Promise<DmPeerReadDto[]> {
    return this.readReceiptsService.getDmPeerReads(
      req.user.id,
      directMessageGroupId,
    );
  }

  /**
   * Get all users who have read a specific message
   * GET /read-receipts/message/:messageId/readers?channelId=xxx or ?directMessageGroupId=xxx
   */
  @Get('message/:messageId/readers')
  @ApiOkResponse({ type: [MessageReaderDto] })
  @CheckedElsewhere('the service checks access to the channel or DM')
  async getMessageReaders(
    @Req() req: AuthenticatedRequest,
    @Param('messageId', ParseUUIDPipe) messageId: string,
    @Query('channelId', OptionalParseUUIDPipe) channelId?: string,
    @Query('directMessageGroupId', OptionalParseUUIDPipe)
    directMessageGroupId?: string,
  ): Promise<MessageReaderDto[]> {
    return this.readReceiptsService.getMessageReaders(
      messageId,
      channelId,
      directMessageGroupId,
      req.user.id,
    );
  }
}
