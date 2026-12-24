import {
  Controller,
  Get,
  Post,
  Body,
  Param,
  Delete,
  UseGuards,
  HttpCode,
  Req,
  ForbiddenException,
  Query,
  ParseIntPipe,
  DefaultValuePipe,
  ParseUUIDPipe,
} from '@nestjs/common';
import {
  ApiNoContentResponse,
  ApiNotFoundResponse,
  ApiForbiddenResponse,
  ApiOkResponse,
  ApiQuery,
} from '@nestjs/swagger';
import { MembershipService } from './membership.service';
import { CreateMembershipDto } from './dto/create-membership.dto';
import {
  MembershipResponseDto,
  PaginatedMembershipsResponseDto,
} from './dto/membership-response.dto';
import { OnlineMembersDto } from './dto/online-members.dto';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { RbacGuard } from '@/auth/rbac.guard';
import { RequiredActions } from '@/auth/rbac-action.decorator';
import { RbacActions } from '@prisma/client';
import {
  RbacResource,
  RbacResourceType,
  ResourceIdSource,
} from '@/auth/rbac-resource.decorator';

import { AuthenticatedRequest } from '@/types';
import { clampLimit } from '@/common/utils/clamp-limit.util';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';

@Controller('membership')
@UseGuards(JwtAuthGuard, RbacGuard)
export class MembershipController {
  constructor(private readonly membershipService: MembershipService) {}

  @Post()
  @HttpCode(201)
  @RequiredActions(RbacActions.CREATE_MEMBER)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.BODY,
  })
  create(
    @Body() createMembershipDto: CreateMembershipDto,
    @Req() req: AuthenticatedRequest,
  ): Promise<MembershipResponseDto> {
    return this.membershipService.create(createMembershipDto, req.user.id);
  }

  @Get('/community/:communityId')
  @ApiOkResponse({ type: PaginatedMembershipsResponseDto })
  @ApiQuery({ name: 'limit', required: false, type: 'integer' })
  @RequiredActions(RbacActions.READ_MEMBER)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  findAllForCommunity(
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Query('limit', new DefaultValuePipe(100), ParseIntPipe) limit: number,
    @Query('continuationToken') continuationToken?: string,
  ): Promise<PaginatedMembershipsResponseDto> {
    limit = clampLimit(limit, 500);
    return this.membershipService.findAllForCommunity(
      communityId,
      limit,
      continuationToken,
    );
  }

  @Get('/community/:communityId/search')
  @ApiQuery({ name: 'limit', required: false, type: 'integer' })
  @RequiredActions(RbacActions.READ_MEMBER)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  searchCommunityMembers(
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Query('query') query: string,
    @Query('limit', new DefaultValuePipe(10), ParseIntPipe) limit: number,
  ): Promise<MembershipResponseDto[]> {
    return this.membershipService.searchMembers(
      communityId,
      query || '',
      limit,
    );
  }

  @Get('/community/:communityId/online')
  @ApiOkResponse({ type: OnlineMembersDto })
  @RequiredActions(RbacActions.READ_MEMBER)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  findOnline(
    @Param('communityId', ParseUUIDPipe) communityId: string,
  ): Promise<OnlineMembersDto> {
    return this.membershipService.findOnline(communityId);
  }

  @Get('/channel/:channelId/viewers')
  @ApiOkResponse({ type: PaginatedMembershipsResponseDto })
  @ApiQuery({ name: 'limit', required: false, type: 'integer' })
  @ApiQuery({ name: 'continuationToken', required: false, type: 'string' })
  // READ_CHANNEL too: READ_MEMBER alone passes on a channel hidden by an
  // overwrite, since only channel-scoped actions are removed there
  @RequiredActions(RbacActions.READ_MEMBER, RbacActions.READ_CHANNEL)
  @RbacResource({
    type: RbacResourceType.CHANNEL,
    idKey: 'channelId',
    source: ResourceIdSource.PARAM,
  })
  findViewersForChannel(
    @Param('channelId', ParseUUIDPipe) channelId: string,
    @Query('limit', new DefaultValuePipe(100), ParseIntPipe) limit: number,
    @Query('continuationToken') continuationToken?: string,
  ): Promise<PaginatedMembershipsResponseDto> {
    return this.membershipService.findViewersForChannel(
      channelId,
      clampLimit(limit, 500),
      continuationToken,
    );
  }

  @Get('/user/:userId')
  @CheckedElsewhere('refused unless it is your own id')
  findAllForUser(
    @Param('userId', ParseUUIDPipe) userId: string,
    @Req() req: AuthenticatedRequest,
  ): Promise<MembershipResponseDto[]> {
    if (userId !== req.user.id) {
      throw new ForbiddenException('Cannot view other users memberships');
    }
    return this.membershipService.findAllForUser(userId);
  }

  @Get('/my')
  @CheckedElsewhere('own memberships only')
  findMyMemberships(
    @Req() req: AuthenticatedRequest,
  ): Promise<MembershipResponseDto[]> {
    return this.membershipService.findAllForUser(req.user.id);
  }

  @Get('/community/:communityId/user/:userId')
  @RequiredActions(RbacActions.READ_MEMBER)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  findOne(
    @Param('userId', ParseUUIDPipe) userId: string,
    @Param('communityId', ParseUUIDPipe) communityId: string,
  ): Promise<MembershipResponseDto> {
    return this.membershipService.findOne(userId, communityId);
  }

  @Delete('/community/:communityId/user/:userId')
  @HttpCode(204)
  @RequiredActions(RbacActions.DELETE_MEMBER)
  @RbacResource({
    type: RbacResourceType.COMMUNITY,
    idKey: 'communityId',
    source: ResourceIdSource.PARAM,
  })
  remove(
    @Param('userId', ParseUUIDPipe) userId: string,
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Req() req: AuthenticatedRequest,
  ): Promise<void> {
    return this.membershipService.removeByActor(req.user, userId, communityId);
  }

  @Delete('/leave/:communityId')
  @HttpCode(204)
  @ApiNoContentResponse({ description: 'The caller is no longer a member' })
  @ApiForbiddenResponse({
    description: "The community's owner can't leave; transfer ownership first",
  })
  @ApiNotFoundResponse({
    description: 'The caller is not a member of the community',
  })
  @CheckedElsewhere('own membership only')
  leaveCommunity(
    @Param('communityId', ParseUUIDPipe) communityId: string,
    @Req() req: AuthenticatedRequest,
  ): Promise<void> {
    return this.membershipService.leave(req.user.id, communityId);
  }
}
