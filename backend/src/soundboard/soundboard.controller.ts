import {
  Controller,
  Get,
  Post,
  Put,
  Delete,
  Body,
  Param,
  Req,
  HttpCode,
  UseGuards,
  ParseUUIDPipe,
} from '@nestjs/common';
import { ApiOkResponse, ApiCreatedResponse } from '@nestjs/swagger';
import { Throttle } from '@nestjs/throttler';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { RbacGuard } from '@/auth/rbac.guard';
import { RequiredActions } from '@/auth/rbac-action.decorator';
import {
  RbacResource,
  RbacResourceType,
  ResourceIdSource,
} from '@/auth/rbac-resource.decorator';
import { RbacActions } from '@prisma/client';
import { AuthenticatedRequest } from '@/types';
import { SoundboardService } from './soundboard.service';
import { SoundboardPlayService } from './soundboard-play.service';
import { EntranceSoundSettingsService } from './entrance-sound-settings.service';
import {
  EntranceSoundDto,
  SetEntranceSoundDto,
} from './dto/entrance-sound.dto';
import {
  PlaySoundboardSoundDto,
  StopSoundboardSoundDto,
} from './dto/play-soundboard-sound.dto';
import { SoundboardSoundPlayedPayloadDto } from '@/websocket/dto/socket-events.dto';
import { CreateSoundboardSoundDto } from './dto/create-soundboard-sound.dto';
import { SoundboardSoundDto } from './dto/soundboard-sound-response.dto';

@Controller('soundboard')
@UseGuards(JwtAuthGuard, RbacGuard)
export class SoundboardController {
  constructor(
    private readonly soundboardService: SoundboardService,
    private readonly soundboardPlayService: SoundboardPlayService,
    private readonly entranceSoundSettingsService: EntranceSoundSettingsService,
  ) {}

  /**
   * Play a sound to everyone in the voice channel's call. The caller must be
   * in it, not server-muted and not deafened.
   */
  @Post('channel/:channelId/play')
  @ApiCreatedResponse({ type: SoundboardSoundPlayedPayloadDto })
  @RequiredActions(RbacActions.READ_SOUNDBOARD_SOUND, RbacActions.SPEAK)
  @RbacResource({
    type: RbacResourceType.CHANNEL,
    idKey: 'channelId',
    source: ResourceIdSource.PARAM,
  })
  async playSound(
    @Param('channelId', ParseUUIDPipe) channelId: string,
    @Body() dto: PlaySoundboardSoundDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<SoundboardSoundPlayedPayloadDto> {
    return this.soundboardPlayService.play(req.user.id, channelId, dto);
  }

  /**
   * Stop a sound the caller played, for everyone. Does nothing when the caller
   * isn't in the call.
   */
  @Post('channel/:channelId/stop')
  @HttpCode(204)
  @RequiredActions(RbacActions.JOIN_CHANNEL)
  @RbacResource({
    type: RbacResourceType.CHANNEL,
    idKey: 'channelId',
    source: ResourceIdSource.PARAM,
  })
  async stopSound(
    @Param('channelId', ParseUUIDPipe) channelId: string,
    @Body() dto: StopSoundboardSoundDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<void> {
    await this.soundboardPlayService.stop(req.user.id, channelId, dto.playId);
  }

  /**
   * List all soundboard sounds for a community.
   */
  @Get('community/:communityId')
  @ApiOkResponse({ type: [SoundboardSoundDto] })
  @RequiredActions(RbacActions.READ_SOUNDBOARD_SOUND)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  async listCommunitySounds(
    @Param('communityId', ParseUUIDPipe) communityId: string,
  ): Promise<SoundboardSoundDto[]> {
    return this.soundboardService.listCommunitySounds(communityId);
  }

  /** The caller's own entrance sound in a community. */
  @Get('community/:communityId/entrance')
  @ApiOkResponse({ type: EntranceSoundDto })
  @RequiredActions(RbacActions.READ_COMMUNITY)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  async getEntranceSound(
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Req() req: AuthenticatedRequest,
  ): Promise<EntranceSoundDto> {
    return this.entranceSoundSettingsService.getEntranceSound(
      req.user.id,
      communityId,
    );
  }

  /**
   * Pick the caller's entrance sound, or null for none. Picking a sound needs
   * the soundboard right; clearing one does not.
   */
  @Put('community/:communityId/entrance')
  @Throttle({ long: { limit: 10, ttl: 60000 } })
  @ApiOkResponse({ type: EntranceSoundDto })
  @RequiredActions(RbacActions.READ_COMMUNITY)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  async setEntranceSound(
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Body() dto: SetEntranceSoundDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<EntranceSoundDto> {
    return this.entranceSoundSettingsService.setEntranceSound(
      req.user.id,
      communityId,
      dto.soundId,
    );
  }

  /**
   * Create a new soundboard sound from a previously uploaded audio file.
   */
  @Post('community/:communityId')
  @ApiCreatedResponse({ type: SoundboardSoundDto })
  @RequiredActions(RbacActions.CREATE_SOUNDBOARD_SOUND)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  async createSound(
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Body() dto: CreateSoundboardSoundDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<SoundboardSoundDto> {
    return this.soundboardService.createSound(communityId, req.user.id, dto);
  }

  /**
   * Delete a soundboard sound.
   */
  @Delete('community/:communityId/:soundId')
  @HttpCode(204)
  @RequiredActions(RbacActions.DELETE_SOUNDBOARD_SOUND)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  async deleteSound(
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Param('soundId', ParseUUIDPipe) soundId: string,
  ): Promise<void> {
    return this.soundboardService.deleteSound(communityId, soundId);
  }
}
