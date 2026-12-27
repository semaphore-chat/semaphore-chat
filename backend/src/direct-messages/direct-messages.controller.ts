import {
  Controller,
  Get,
  Post,
  Body,
  Param,
  Delete,
  HttpCode,
  UseGuards,
  Req,
  Query,
  DefaultValuePipe,
  ParseIntPipe,
  ParseUUIDPipe,
} from '@nestjs/common';
import { ApiOkResponse, ApiQuery } from '@nestjs/swagger';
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
import { DirectMessagesService } from './direct-messages.service';
import { CreateDmGroupDto } from './dto/create-dm-group.dto';
import { AddMembersDto } from './dto/add-members.dto';
import { DmGroupResponseDto } from './dto/dm-group-response.dto';
import { SealedMessagesPageDto } from './dto/sealed-messages.dto';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { clampLimit } from '@/common/utils/clamp-limit.util';
import { MAX_SEALED_PAGE } from './direct-messages.constants';

const READ_LIMIT = { long: { limit: 120, ttl: 60000 } };

@Controller('direct-messages')
@UseGuards(JwtAuthGuard, RbacGuard)
export class DirectMessagesController {
  constructor(private readonly directMessagesService: DirectMessagesService) {}

  @Get()
  @CheckedElsewhere('own memberships only')
  async findUserDmGroups(
    @Req() req: { user: { id: string } },
  ): Promise<DmGroupResponseDto[]> {
    return this.directMessagesService.findUserDmGroups(req.user.id);
  }

  @Post()
  // No RBAC required - creating DMs is a basic user action available to all authenticated users
  // The JwtAuthGuard already ensures the user is authenticated
  @CheckedElsewhere('any signed-in user; blocks are checked in both directions')
  async createDmGroup(
    @Body() createDmGroupDto: CreateDmGroupDto,
    @Req() req: { user: { id: string } },
  ): Promise<DmGroupResponseDto> {
    return this.directMessagesService.createDmGroup(
      createDmGroupDto,
      req.user.id,
    );
  }

  @Get(':id')
  @RequiredActions(RbacActions.READ_MESSAGE)
  @RbacResource({
    type: RbacResourceType.DM_GROUP,
    idKey: 'id',
    source: ResourceIdSource.PARAM,
  })
  async findDmGroup(
    @Param('id', ParseUUIDPipe) id: string,
    @Req() req: { user: { id: string } },
  ): Promise<DmGroupResponseDto> {
    return this.directMessagesService.findDmGroup(id, req.user.id);
  }

  @Get(':id/sealed')
  @Throttle(READ_LIMIT)
  @ApiOkResponse({ type: SealedMessagesPageDto })
  @ApiQuery({ name: 'limit', required: false, type: 'integer' })
  @ApiQuery({ name: 'before', required: false, type: 'string' })
  @RequiredActions(RbacActions.READ_MESSAGE)
  @RbacResource({
    type: RbacResourceType.DM_GROUP,
    idKey: 'id',
    source: ResourceIdSource.PARAM,
  })
  async findSealedMessages(
    @Param('id', ParseUUIDPipe) id: string,
    @Req() req: { user: { id: string } },
    @Query('limit', new DefaultValuePipe(MAX_SEALED_PAGE), ParseIntPipe)
    limit: number,
    @Query('before') before?: string,
  ): Promise<SealedMessagesPageDto> {
    return this.directMessagesService.findSealedMessages(
      id,
      req.user.id,
      before || undefined,
      clampLimit(limit, MAX_SEALED_PAGE),
    );
  }

  @Post(':id/members')
  @RequiredActions(RbacActions.CREATE_MESSAGE)
  @RbacResource({
    type: RbacResourceType.DM_GROUP,
    idKey: 'id',
    source: ResourceIdSource.PARAM,
  })
  async addMembers(
    @Param('id', ParseUUIDPipe) id: string,
    @Body() addMembersDto: AddMembersDto,
    @Req() req: { user: { id: string } },
  ): Promise<DmGroupResponseDto> {
    return this.directMessagesService.addMembers(
      id,
      addMembersDto,
      req.user.id,
    );
  }

  @Delete(':id/members/me')
  @HttpCode(204)
  @RequiredActions(RbacActions.DELETE_MESSAGE)
  @RbacResource({
    type: RbacResourceType.DM_GROUP,
    idKey: 'id',
    source: ResourceIdSource.PARAM,
  })
  async leaveDmGroup(
    @Param('id', ParseUUIDPipe) id: string,
    @Req() req: { user: { id: string } },
  ): Promise<void> {
    return this.directMessagesService.leaveDmGroup(id, req.user.id);
  }
}
