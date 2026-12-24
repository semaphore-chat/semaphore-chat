import {
  Controller,
  Get,
  Post,
  Put,
  Delete,
  Body,
  Param,
  Query,
  UseGuards,
  Req,
  Res,
  HttpCode,
  ParseUUIDPipe,
} from '@nestjs/common';
import { ApiOkResponse, getSchemaPath } from '@nestjs/swagger';
import { Response } from 'express';
import { NotificationsService } from './notifications.service';
import { UpdateNotificationSettingsDto } from './dto/update-notification-settings.dto';
import { UpdateChannelOverrideDto } from './dto/update-channel-override.dto';
import { NotificationQueryDto } from './dto/notification-query.dto';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { AuthenticatedRequest } from '@/types';

import {
  NotificationDto,
  NotificationListResponseDto,
  UnreadCountResponseDto,
  UserNotificationSettingsDto,
  ChannelNotificationOverrideDto,
} from './dto/notification-response.dto';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';

@Controller('notifications')
@UseGuards(JwtAuthGuard)
export class NotificationsController {
  constructor(
    private readonly notificationsService: NotificationsService,
  ) {}

  /**
   * Get notifications for current user with pagination
   * GET /notifications?unreadOnly=true&limit=50&offset=0
   */
  @Get()
  @ApiOkResponse({ type: NotificationListResponseDto })
  @CheckedElsewhere('own user id, and only what you can still see')
  async getNotifications(
    @Req() req: AuthenticatedRequest,
    @Query() query: NotificationQueryDto,
  ): Promise<NotificationListResponseDto> {
    // One view of access for the page, the total and the unread count
    const access = await this.notificationsService.accessFilter(req.user.id);
    const [notifications, total, unreadCount] = await Promise.all([
      this.notificationsService.getUserNotifications(
        req.user.id,
        query,
        access,
      ),
      this.notificationsService.countUserNotifications(
        req.user.id,
        query,
        access,
      ),
      this.notificationsService.getUnreadCount(req.user.id, access),
    ]);

    // Return response matching frontend NotificationListResponse interface
    return {
      notifications: notifications.map(({ channel, ...notification }) => ({
        ...notification,
        communityId: channel?.communityId ?? null,
        channelName: channel?.name ?? null,
      })),
      total,
      unreadCount,
    };
  }

  /**
   * Get unread notification count
   * GET /notifications/unread-count
   */
  @Get('unread-count')
  @ApiOkResponse({ type: UnreadCountResponseDto })
  @CheckedElsewhere('own user id, and only what you can still see')
  async getUnreadCount(
    @Req() req: AuthenticatedRequest,
  ): Promise<UnreadCountResponseDto> {
    const count = await this.notificationsService.getUnreadCount(req.user.id);
    return { count };
  }

  /**
   * Mark a notification as read
   * POST /notifications/:id/read
   */
  @Post(':id/read')
  @HttpCode(200)
  @ApiOkResponse({ type: NotificationDto })
  @CheckedElsewhere('own user id, and only what you can still see')
  async markAsRead(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) notificationId: string,
  ): Promise<NotificationDto> {
    return this.notificationsService.markAsRead(notificationId, req.user.id);
  }

  /**
   * Mark all notifications as read
   * POST /notifications/read-all
   */
  @Post('read-all')
  @HttpCode(200)
  @ApiOkResponse({ type: UnreadCountResponseDto })
  @CheckedElsewhere('own user id only')
  async markAllAsRead(
    @Req() req: AuthenticatedRequest,
  ): Promise<{ count: number }> {
    return this.notificationsService.markAllAsRead(req.user.id);
  }

  /**
   * Dismiss a notification
   * POST /notifications/:id/dismiss
   */
  @Post(':id/dismiss')
  @HttpCode(200)
  @ApiOkResponse({ type: NotificationDto })
  @CheckedElsewhere('own notifications only')
  async dismissNotification(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) notificationId: string,
  ): Promise<NotificationDto> {
    return this.notificationsService.dismissNotification(
      notificationId,
      req.user.id,
    );
  }

  /**
   * Delete a notification
   * DELETE /notifications/:id
   */
  @Delete(':id')
  @HttpCode(204)
  @CheckedElsewhere('own notifications only')
  async deleteNotification(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) notificationId: string,
  ): Promise<void> {
    await this.notificationsService.deleteNotification(
      notificationId,
      req.user.id,
    );
  }

  /**
   * Get user notification settings
   * GET /notifications/settings
   */
  @Get('settings')
  @ApiOkResponse({ type: UserNotificationSettingsDto })
  @CheckedElsewhere('own user id only')
  async getSettings(
    @Req() req: AuthenticatedRequest,
  ): Promise<UserNotificationSettingsDto> {
    return this.notificationsService.getUserSettings(req.user.id);
  }

  /**
   * Update user notification settings
   * PUT /notifications/settings
   */
  @Put('settings')
  @ApiOkResponse({ type: UserNotificationSettingsDto })
  @CheckedElsewhere('own user id only')
  async updateSettings(
    @Req() req: AuthenticatedRequest,
    @Body() dto: UpdateNotificationSettingsDto,
  ): Promise<UserNotificationSettingsDto> {
    return this.notificationsService.updateUserSettings(req.user.id, dto);
  }

  /**
   * All of the current user's channel notification overrides, for channels they
   * can still see
   * GET /notifications/channel-overrides
   */
  @Get('channel-overrides')
  @ApiOkResponse({ type: [ChannelNotificationOverrideDto] })
  @CheckedElsewhere('own user id only')
  async getChannelOverrides(
    @Req() req: AuthenticatedRequest,
  ): Promise<ChannelNotificationOverrideDto[]> {
    return this.notificationsService.getChannelOverrides(req.user.id);
  }

  /**
   * Get channel notification override
   * GET /notifications/channels/:channelId/override
   *
   * Answers JSON null when the user has no override: an empty 200 body cannot
   * be decoded by generated API clients.
   */
  @Get('channels/:channelId/override')
  @ApiOkResponse({
    description: 'The override, or null when the user has none',
    schema: {
      nullable: true,
      allOf: [{ $ref: getSchemaPath(ChannelNotificationOverrideDto) }],
    },
  })
  @CheckedElsewhere('own user id only')
  async getChannelOverride(
    @Req() req: AuthenticatedRequest,
    @Param('channelId', ParseUUIDPipe) channelId: string,
    @Res() res: Response,
  ): Promise<void> {
    const override = await this.notificationsService.getChannelOverride(
      req.user.id,
      channelId,
    );
    res.json(override);
  }

  /**
   * Set channel notification override
   * PUT /notifications/channels/:channelId/override
   */
  @Put('channels/:channelId/override')
  @ApiOkResponse({ type: ChannelNotificationOverrideDto })
  @CheckedElsewhere(
    'own setting; the service requires that you can see the channel',
  )
  async setChannelOverride(
    @Req() req: AuthenticatedRequest,
    @Param('channelId', ParseUUIDPipe) channelId: string,
    @Body() dto: UpdateChannelOverrideDto,
  ): Promise<ChannelNotificationOverrideDto> {
    return this.notificationsService.setChannelOverride(
      req.user.id,
      channelId,
      dto,
    );
  }

  /**
   * Delete channel notification override
   * DELETE /notifications/channels/:channelId/override
   */
  @Delete('channels/:channelId/override')
  @HttpCode(204)
  @CheckedElsewhere('own user id only')
  async deleteChannelOverride(
    @Req() req: AuthenticatedRequest,
    @Param('channelId', ParseUUIDPipe) channelId: string,
  ): Promise<void> {
    await this.notificationsService.deleteChannelOverride(
      req.user.id,
      channelId,
    );
  }
}
