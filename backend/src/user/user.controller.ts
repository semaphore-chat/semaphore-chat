import {
  Controller,
  Post,
  Body,
  Get,
  Param,
  NotFoundException,
  UseGuards,
  Query,
  ParseIntPipe,
  Patch,
  Req,
  Delete,
  UseInterceptors,
  ClassSerializerInterceptor,
  ParseUUIDPipe,
  DefaultValuePipe,
} from '@nestjs/common';
import { ApiOkResponse, ApiCreatedResponse, ApiQuery } from '@nestjs/swagger';
import { UserService } from './user.service';
import { CreateUserDto } from './dto/create-user.dto';
import {
  UserEntity,
  AdminUserListResponseDto,
  BlockedStatusResponseDto,
} from './dto/user-response.dto';
import { AdminUserEntity } from './dto/admin-user-response.dto';
import { UpdateProfileDto } from './dto/update-profile.dto';
import { UpdateUserRoleDto } from './dto/update-user-role.dto';
import { SetUserBanStatusDto } from './dto/ban-user.dto';
import { SetUserPasswordDto } from './dto/set-user-password.dto';
import { AdminUserListQueryDto } from './dto/admin-user-list-query.dto';
import { Public } from '@/auth/public.decorator';
import { Throttle } from '@nestjs/throttler';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { RbacGuard } from '@/auth/rbac.guard';
import { RequiredActions } from '@/auth/rbac-action.decorator';
import { RbacActions } from '@prisma/client';
import { RbacResource, RbacResourceType } from '@/auth/rbac-resource.decorator';
import { AuthenticatedRequest } from '@/types';

import { SuccessResponseDto } from '@/common/dto/common-response.dto';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';

@Controller('users')
@UseInterceptors(ClassSerializerInterceptor)
export class UserController {
  constructor(private readonly userService: UserService) {}

  @Post()
  @Public()
  @Throttle({ short: { limit: 3, ttl: 1000 }, long: { limit: 10, ttl: 60000 } })
  @ApiCreatedResponse({ type: UserEntity })
  async register(@Body() dto: CreateUserDto): Promise<UserEntity> {
    const user = new UserEntity(
      await this.userService.createUser(
        dto.code,
        dto.username,
        dto.password,
        dto.email,
      ),
    );

    return user;
  }

  @Get('profile')
  @UseGuards(JwtAuthGuard)
  @ApiOkResponse({ type: UserEntity })
  @CheckedElsewhere('own user id only')
  async getProfile(@Req() req: AuthenticatedRequest): Promise<UserEntity> {
    const profile = await this.userService.findById(req.user.id);
    if (!profile) {
      // This should never happen but let's make the linter happy
      throw new NotFoundException('User not found');
    }

    return new UserEntity(profile);
  }

  @Patch('profile')
  @UseGuards(JwtAuthGuard)
  @ApiOkResponse({ type: UserEntity })
  @CheckedElsewhere('own user id only; pictures must be your own uploads')
  async updateProfile(
    @Req() req: AuthenticatedRequest,
    @Body() updateProfileDto: UpdateProfileDto,
  ): Promise<UserEntity> {
    return this.userService.updateProfile(req.user.id, updateProfileDto);
  }

  @Get('username/:name')
  @UseGuards(JwtAuthGuard)
  @ApiOkResponse({ type: UserEntity })
  @CheckedElsewhere('public profile of any user')
  async getUserByName(@Param('name') username: string): Promise<UserEntity> {
    const user = await this.userService.findByUsername(username);

    if (!user) {
      throw new NotFoundException('User not found');
    }

    const mapped = new UserEntity(user);
    return mapped;
  }

  @Get('search')
  @UseGuards(JwtAuthGuard)
  @ApiOkResponse({ type: [UserEntity] })
  @ApiQuery({ name: 'limit', required: false, type: 'integer' })
  @ApiQuery({ name: 'communityId', required: false })
  @CheckedElsewhere(
    'people from your communities or an exact username, unless you hold READ_USER',
  )
  searchUsers(
    @Req() req: AuthenticatedRequest,
    @Query('q') query: string,
    @Query('communityId') communityId?: string,
    @Query('limit', new DefaultValuePipe(25), ParseIntPipe) limit?: number,
  ): Promise<UserEntity[]> {
    return this.userService.searchUsers(query, communityId, limit, req.user);
  }

  // ============================================
  // Admin User Management Endpoints
  // ============================================

  /**
   * Get all users with admin-level details (includes ban status)
   */
  @Get('admin/list')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.READ_USER)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: AdminUserListResponseDto })
  async findAllUsersAdmin(
    @Query() query: AdminUserListQueryDto,
  ): Promise<AdminUserListResponseDto> {
    const limit = query.limit ?? 50;
    const filters = {
      banned:
        query.banned === 'true'
          ? true
          : query.banned === 'false'
            ? false
            : undefined,
      role: query.role,
      search: query.search,
    };
    return this.userService.findAllAdmin(
      limit,
      query.continuationToken,
      filters,
    );
  }

  /**
   * Get a single user with admin-level details
   */
  @Get('admin/:id')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.READ_USER)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: AdminUserEntity })
  async getUserByIdAdmin(
    @Param('id', ParseUUIDPipe) id: string,
  ): Promise<AdminUserEntity> {
    const user = await this.userService.findByIdAdmin(id);
    if (!user) {
      throw new NotFoundException('User not found');
    }
    return user;
  }

  /**
   * Update a user's instance role (OWNER/USER)
   */
  @Patch('admin/:id/role')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.UPDATE_USER)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: AdminUserEntity })
  async updateUserRole(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
    @Body() dto: UpdateUserRoleDto,
  ): Promise<AdminUserEntity> {
    return this.userService.updateUserRole(id, dto.role, req.user.id);
  }

  /**
   * Ban or unban a user
   */
  @Patch('admin/:id/ban')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.BAN_USER)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: AdminUserEntity })
  async setBanStatus(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
    @Body() dto: SetUserBanStatusDto,
  ): Promise<AdminUserEntity> {
    return this.userService.setBanStatus(id, dto.banned, req.user.id);
  }

  /**
   * Set a new password for a user (admin password override).
   * Ends the user's sessions: refresh and access tokens revoked, sockets
   * disconnected.
   */
  @Patch('admin/:id/password')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.UPDATE_USER)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: AdminUserEntity })
  async setUserPassword(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
    @Body() dto: SetUserPasswordDto,
  ): Promise<AdminUserEntity> {
    return this.userService.setUserPassword(id, dto.password, req.user.id);
  }

  /**
   * Remove a user's link to the sign-in provider (admin action).
   * Ends the user's sessions, like a password override.
   */
  @Delete('admin/:id/provider-link')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.UPDATE_USER)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: AdminUserEntity })
  async removeProviderLink(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
  ): Promise<AdminUserEntity> {
    return this.userService.removeProviderLink(id, req.user.id);
  }

  /**
   * Delete a user account (admin action)
   */
  @Delete('admin/:id')
  @UseGuards(JwtAuthGuard, RbacGuard)
  @RequiredActions(RbacActions.DELETE_USER)
  @RbacResource({ type: RbacResourceType.INSTANCE })
  @ApiOkResponse({ type: SuccessResponseDto })
  async deleteUser(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
  ): Promise<{ success: boolean }> {
    await this.userService.deleteUser(id, req.user.id);
    return { success: true };
  }

  // ============================================
  // User Blocking Endpoints
  // ============================================

  /**
   * Block a user
   */
  @Post('block/:userId')
  @UseGuards(JwtAuthGuard)
  @ApiCreatedResponse({ type: SuccessResponseDto })
  @CheckedElsewhere('own block list only')
  async blockUser(
    @Req() req: AuthenticatedRequest,
    @Param('userId', ParseUUIDPipe) userId: string,
  ): Promise<{ success: boolean }> {
    await this.userService.blockUser(req.user.id, userId);
    return { success: true };
  }

  /**
   * Unblock a user
   */
  @Delete('block/:userId')
  @UseGuards(JwtAuthGuard)
  @ApiOkResponse({ type: SuccessResponseDto })
  @CheckedElsewhere('own block list only')
  async unblockUser(
    @Req() req: AuthenticatedRequest,
    @Param('userId', ParseUUIDPipe) userId: string,
  ): Promise<{ success: boolean }> {
    await this.userService.unblockUser(req.user.id, userId);
    return { success: true };
  }

  /**
   * Get list of blocked users
   */
  @Get('blocked')
  @UseGuards(JwtAuthGuard)
  @ApiOkResponse({ type: [UserEntity] })
  @CheckedElsewhere('own block list only')
  async getBlockedUsers(
    @Req() req: AuthenticatedRequest,
  ): Promise<UserEntity[]> {
    return this.userService.getBlockedUsers(req.user.id);
  }

  /**
   * Check if a specific user is blocked
   */
  @Get('blocked/:userId')
  @UseGuards(JwtAuthGuard)
  @ApiOkResponse({ type: BlockedStatusResponseDto })
  @CheckedElsewhere('own block list only')
  async isUserBlocked(
    @Req() req: AuthenticatedRequest,
    @Param('userId', ParseUUIDPipe) userId: string,
  ): Promise<BlockedStatusResponseDto> {
    const blocked = await this.userService.isUserBlocked(req.user.id, userId);
    return { blocked };
  }

  @Get(':id')
  @UseGuards(JwtAuthGuard)
  @ApiOkResponse({ type: UserEntity })
  @CheckedElsewhere('public profile of any user')
  async getUserById(
    @Param('id', ParseUUIDPipe) id: string,
  ): Promise<UserEntity> {
    const user = await this.userService.findById(id);

    if (!user) {
      throw new NotFoundException('User not found');
    }

    const mapped = new UserEntity(user);
    return mapped;
  }
}
