import {
  Body,
  Controller,
  Delete,
  Get,
  HttpCode,
  Logger,
  Param,
  ParseUUIDPipe,
  Post,
  Put,
  Query,
  Req,
  UseGuards,
} from '@nestjs/common';
import { Throttle } from '@nestjs/throttler';
import { ApiOkResponse, ApiCreatedResponse, ApiQuery } from '@nestjs/swagger';
import { InviteService } from './invite.service';
import { RbacActions } from '@prisma/client';
import { CreateInviteDto } from './dto/create-invite.dto';
import { InviteResponseDto } from './dto/invite-response.dto';
import { PublicInviteDto } from './dto/public-invite.dto';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { Public } from '@/auth/public.decorator';
import { RbacGuard } from '@/auth/rbac.guard';
import { RequiredActions } from '@/auth/rbac-action.decorator';
import {
  RbacResource,
  RbacResourceType,
  ResourceIdSource,
} from '@/auth/rbac-resource.decorator';
import { AuthenticatedRequest } from '@/types';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { CustomLinkService } from './custom-link.service';
import { CustomLinkDto, SetCustomLinkDto } from './dto/custom-link.dto';

@Controller('invite')
export class InviteController {
  private readonly logger = new Logger(InviteController.name);

  constructor(
    private readonly inviteService: InviteService,
    private readonly customLinkService: CustomLinkService,
  ) {}

  @Get('custom/:communityId')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.CREATE_INVITE)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  @ApiOkResponse({ type: CustomLinkDto })
  async getCustomLink(
    @Param('communityId', ParseUUIDPipe) communityId: string,
  ): Promise<CustomLinkDto> {
    return this.customLinkService.get(communityId);
  }

  @Put('custom/:communityId')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.UPDATE_COMMUNITY, RbacActions.CREATE_INVITE)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  // Low, so the "taken" answer isn't a fast way to look for names.
  @Throttle({ short: { limit: 3, ttl: 1000 }, long: { limit: 10, ttl: 60000 } })
  @ApiOkResponse({ type: CustomLinkDto })
  async setCustomLink(
    @Req() req: AuthenticatedRequest,
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Body() dto: SetCustomLinkDto,
  ): Promise<CustomLinkDto> {
    const link = await this.customLinkService.set(
      req.user,
      communityId,
      dto.name,
    );
    this.logger.log(
      `User ${req.user.id} set the custom link of community ${communityId}`,
    );
    return link;
  }

  @Delete('custom/:communityId')
  @HttpCode(204)
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.UPDATE_COMMUNITY, RbacActions.CREATE_INVITE)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  async removeCustomLink(
    @Req() req: AuthenticatedRequest,
    @Param('communityId', ParseUUIDPipe) communityId: string,
  ): Promise<void> {
    await this.customLinkService.remove(req.user, communityId);
    this.logger.log(
      `User ${req.user.id} removed the custom link of community ${communityId}`,
    );
  }

  // The service decides: the community's own CREATE_INVITE in every community
  // the invite names, or instance invite authority (#685).
  @Post()
  @UseGuards(JwtAuthGuard)
  @ApiCreatedResponse({ type: InviteResponseDto })
  @CheckedElsewhere(
    'named communities: CREATE_INVITE in each, or full instance authority; none named: CREATE_INSTANCE_INVITE',
  )
  async createInvite(
    @Req() req: AuthenticatedRequest,
    @Body() dto: CreateInviteDto,
  ): Promise<InviteResponseDto> {
    return this.inviteService.createInvite(
      req.user,
      dto.maxUses,
      dto.validUntil,
      dto.communityIds,
    );
  }

  @Get()
  @UseGuards(JwtAuthGuard)
  @ApiQuery({
    name: 'communityId',
    required: false,
    description: 'Only the invites that include this community',
  })
  @ApiOkResponse({ type: [InviteResponseDto] })
  @CheckedElsewhere(
    'no community named: READ_INSTANCE_INVITE, own invites only; one named: full instance authority, or CREATE_INVITE in it and in every community of each invite shown',
  )
  async getInvites(
    @Req() req: AuthenticatedRequest,
    @Query('communityId') communityId?: string,
  ): Promise<InviteResponseDto[]> {
    return this.inviteService.getInvites(req.user, communityId);
  }

  @Get('public/:code')
  @Public()
  @Throttle({ short: { limit: 5, ttl: 1000 }, long: { limit: 20, ttl: 60000 } })
  @ApiOkResponse({ type: PublicInviteDto })
  async getPublicInvite(@Param('code') code: string): Promise<PublicInviteDto> {
    return this.inviteService.getPublicInvite(code);
  }

  @Get(':code')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.READ_INSTANCE_INVITE)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: InviteResponseDto })
  async getInvite(
    @Param('code') code: string,
  ): Promise<InviteResponseDto | null> {
    return this.inviteService.getInviteByCode(code);
  }

  @Delete(':code')
  @HttpCode(204)
  @UseGuards(JwtAuthGuard)
  @CheckedElsewhere(
    'creator, DELETE_INSTANCE_INVITE, or DELETE_INVITE in every community of the invite',
  )
  async deleteInvite(
    @Req() req: AuthenticatedRequest,
    @Param('code') code: string,
  ): Promise<void> {
    return this.inviteService.deleteInvite(req.user, code);
  }
}
