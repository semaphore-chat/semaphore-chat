import {
  Body,
  Controller,
  Get,
  Patch,
  UseGuards,
  UseInterceptors,
  ClassSerializerInterceptor,
} from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { ConfigService } from '@nestjs/config';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import { InstanceService } from './instance.service';
import { API_LEVEL } from './api-level.constant';
import { RbacActions } from '@prisma/client';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { RbacGuard } from '@/auth/rbac.guard';
import { RequiredActions } from '@/auth/rbac-action.decorator';
import { RbacResource, RbacResourceType } from '@/auth/rbac-resource.decorator';
import { Public } from '@/auth/public.decorator';
import {
  MAX_AUDIO_ATTACHMENT_BYTES,
  MAX_DOCUMENT_ATTACHMENT_BYTES,
  MAX_IMAGE_ATTACHMENT_BYTES,
  MAX_VIDEO_ATTACHMENT_BYTES,
} from '@/common/constants/storage-limits.constant';
import { MailerService } from '@/mailer/mailer.service';
import { OidcSettingsService } from '@/oidc/oidc-settings.service';
import { UpdateInstanceSettingsDto } from './dto/update-instance-settings.dto';
import { InstanceSettingsResponseDto } from './dto/instance-settings-response.dto';
import {
  PublicSettingsResponseDto,
  InstanceStatsResponseDto,
} from './dto/instance-response.dto';

@Controller('instance')
@UseInterceptors(ClassSerializerInterceptor)
export class InstanceController {
  constructor(
    private readonly instanceService: InstanceService,
    private readonly configService: ConfigService,
    private readonly mailerService: MailerService,
    private readonly oidcSettings: OidcSettingsService,
  ) {}

  /**
   * Get instance settings (public - needed for registration mode)
   */
  @Get('settings/public')
  @Public()
  @ApiOkResponse({ type: PublicSettingsResponseDto })
  async getPublicSettings(): Promise<PublicSettingsResponseDto> {
    const settings = await this.instanceService.getSettings();
    const provider = await this.oidcSettings.getProvider();
    return {
      name: settings.name,
      apiLevel: API_LEVEL,
      registrationMode: settings.registrationMode,
      maxFileSizeBytes: Number(settings.maxFileSizeBytes),
      attachmentTypeCaps: {
        imageBytes: MAX_IMAGE_ATTACHMENT_BYTES,
        videoBytes: MAX_VIDEO_ATTACHMENT_BYTES,
        audioBytes: MAX_AUDIO_ATTACHMENT_BYTES,
        documentBytes: MAX_DOCUMENT_ATTACHMENT_BYTES,
      },
      maxMessageLength: MAX_MESSAGE_LENGTH,
      gifSearchEnabled: Boolean(this.configService.get('GIPHY_API_KEY')),
      passwordResetEnabled: this.mailerService.isEnabled,
      desktopBrowserLogin: true,
      appBrowserLogin: true,
      passwordSignIn: settings.passwordSignIn,
      oidc: provider && {
        buttonText: provider.buttonText,
        autoLaunch: provider.autoLaunch,
        startUrl: provider.startUrl,
      },
    };
  }

  /**
   * Get full instance settings (admin only)
   */
  @Get('settings')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.READ_INSTANCE_SETTINGS)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: InstanceSettingsResponseDto })
  async getSettings(): Promise<InstanceSettingsResponseDto> {
    const settings = await this.instanceService.getSettings();
    return new InstanceSettingsResponseDto(settings);
  }

  /**
   * Update instance settings (admin only)
   */
  @Patch('settings')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.UPDATE_INSTANCE_SETTINGS)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: InstanceSettingsResponseDto })
  async updateSettings(
    @Body() dto: UpdateInstanceSettingsDto,
  ): Promise<InstanceSettingsResponseDto> {
    const settings = await this.instanceService.updateSettings(dto);
    return new InstanceSettingsResponseDto(settings);
  }

  /**
   * Get instance statistics (admin only)
   */
  @Get('stats')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.READ_INSTANCE_STATS)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: InstanceStatsResponseDto })
  async getStats(): Promise<InstanceStatsResponseDto> {
    return this.instanceService.getStats();
  }
}
