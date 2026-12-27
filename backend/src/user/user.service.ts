import {
  ConflictException,
  ForbiddenException,
  Injectable,
  NotFoundException,
  Logger,
} from '@nestjs/common';
import {
  BULK_DELETE_TRANSACTION,
  releaseOwnedFiles,
  releaseUnusedProfilePictures,
} from '@/common/utils/file-release.utils';
import {
  Friendship,
  FriendshipStatus,
  InstanceInvite,
  InstanceRole,
  RegistrationMode,
  User,
  Prisma,
  RbacActions,
  ResourceType,
  CommunityCustomLink,
} from '@prisma/client';
import { NEW_ACCOUNT_APPEARANCE } from '@/appearance-settings/new-account-appearance.constant';
import { assertOwnFiles } from '@/common/utils/attachable-files.utils';
import { escapeLikePattern } from '@/common/utils/escape-like.util';
import { lockUserPair } from '@/common/utils/user-pair-lock.util';
import { AdminUserEntity } from './dto/admin-user-response.dto';
import * as bcrypt from 'bcrypt';
import { DatabaseService } from '../database/database.service';
import { InviteService } from '../invite/invite.service';
import { CustomLinkService } from '../invite/custom-link.service';
import { ChannelsService } from '../channels/channels.service';
import { CommunityRolesService } from '../roles/community-roles.service';
import {
  EpochBump,
  PermissionsCacheService,
} from '../roles/permissions-cache.service';
import { EventEmitter2 } from '@nestjs/event-emitter';
import {
  RoomEvents,
  type UserBlocksChangedEvent,
} from '@/rooms/room-subscription.events';
import { UserEntity } from './dto/user-response.dto';
import { UpdateProfileDto } from './dto/update-profile.dto';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import { SessionRevocationService } from '@/auth/session-revocation.service';
import { PermissionsService } from '@/roles/permissions.service';
import { InstanceRolesService } from '../roles/instance-roles.service';
import { InstanceService } from '../instance/instance.service';
import { RbacResourceType } from '@/auth/rbac-resource.decorator';

import {
  AuthAttemptLimiter,
  loginFailureGroup,
} from '@/auth/auth-attempt-limiter.service';
import { passwordSignInOffException } from '@/auth/account-status.util';
import { lockOidcSettings } from '@/auth/session-lock.util';
import { linkedOwnersWhere } from '@/oidc/provider-proof';
import { ErrorCode } from '@semaphore-chat/shared';
import { lockCommunityShared } from '@/channels/channel-lock.util';
import { disableInvitesOfAccount } from '@/invite/invite-lifecycle.util';
import {
  HashedPassword,
  hashPassword,
  removeProviderLinks,
  replacePassword,
} from '@/common/utils/password.utils';

/** Results of one user search, by default and at most. */
const SEARCH_DEFAULT_LIMIT = 25;
const SEARCH_MAX_LIMIT = 50;

export type { HashedPassword };

/** What UserService.createAccount stores; the caller has checked it all. */
export interface NewAccount {
  /** Stored in lower case. */
  username: string;
  displayName: string;
  email?: string | null;
  /** Null: the account signs in at the provider only. */
  hashedPassword: string | null;
  /** The instance invite to redeem: it names the communities to join. */
  invite: InstanceInvite | null;
  /**
   * A community's custom link, used when there is no invite: it names the one
   * community to join, and never makes an owner.
   */
  customLink?: Pick<CommunityCustomLink, 'communityId' | 'name'> | null;
  /** The person at the provider the account belongs to. */
  identity?: {
    issuer: string;
    subject: string;
    label?: string | null;
    provenWith?: string;
  };
}

/**
 * The event a friendship's own remove path emits, for a row a block deleted: an
 * accepted friendship was removed; a pending request the blocker sent was
 * cancelled, one they received was declined.
 */
function friendshipRemovedEvent(
  friendship: Pick<Friendship, 'status' | 'userAId'>,
  blockerId: string,
): RoomEvents {
  if (friendship.status === FriendshipStatus.ACCEPTED) {
    return RoomEvents.FRIEND_REMOVED;
  }
  return friendship.userAId === blockerId
    ? RoomEvents.FRIEND_REQUEST_CANCELLED
    : RoomEvents.FRIEND_REQUEST_DECLINED;
}

@Injectable()
export class UserService {
  private readonly logger = new Logger(UserService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private instanceInviteService: InviteService,
    private channelsService: ChannelsService,
    private communityRolesService: CommunityRolesService,
    private readonly eventEmitter: EventEmitter2,
    private readonly permissionsCacheService: PermissionsCacheService,
    private readonly sessionRevocationService: SessionRevocationService,
    private readonly permissionsService: PermissionsService,
    private readonly instanceRolesService: InstanceRolesService,
    private readonly instanceService: InstanceService,
    private readonly attemptLimiter: AuthAttemptLimiter,
    private readonly customLinkService: CustomLinkService,
  ) {}

  async findByUsername(username: string): Promise<User | null> {
    return this.databaseService.user.findUnique({
      where: { username },
    });
  }

  async findById(id: string): Promise<User | null> {
    return this.databaseService.user.findUnique({
      where: { id },
    });
  }

  /**
   * Auth-scoped lookup: public fields plus the ban flag only. Use this for
   * authentication paths that stash the user on long-lived objects (e.g.
   * socket handshakes) so sensitive columns like hashedPassword are never
   * fetched. Mirrors jwt.strategy's select.
   */
  async findAuthUserById(id: string) {
    return this.databaseService.user.findUnique({
      where: { id },
      select: { ...PUBLIC_USER_SELECT, banned: true },
    });
  }

  async createUser(
    code: string | undefined,
    username: string,
    password: string,
    email?: string,
  ): Promise<User> {
    const { registrationMode, passwordSignIn } =
      await this.instanceService.getSettings();

    if (!passwordSignIn) {
      throw passwordSignInOffException();
    }

    // Closed means closed: refusing before the invite lookup keeps a valid
    // code from being redeemed on a server that takes no registrations.
    if (registrationMode === RegistrationMode.CLOSED) {
      throw new ForbiddenException('Registration is closed on this server');
    }

    // INVITE_ONLY needs a code; OPEN redeems a code when one is given. Either
    // way an invalid or missing required code is refused before anything
    // reveals whether a name or email is taken.
    let invite: InstanceInvite | null = null;
    let customLink: CommunityCustomLink | null = null;
    if (registrationMode === RegistrationMode.INVITE_ONLY || code) {
      invite = code ? await this.getInvite(code) : null;
      if (!invite) {
        customLink = code ? await this.getCustomLink(code) : null;
        if (!customLink) {
          throw new NotFoundException('No invite found for the provided code.');
        }
        // A custom link can be guessed: it lets nobody in where that takes an
        // invite
        if (registrationMode !== RegistrationMode.OPEN) {
          throw new ForbiddenException(
            'This link is for people who already have an account here. Ask someone on this server for an invite link.',
            {
              description: 'Forbidden',
              errorCode: ErrorCode.CUSTOM_LINK_NO_SIGN_UP,
            },
          );
        }
      }
    }
    await this.checkForFieldConflicts(username, email);

    return this.createAccount({
      username,
      displayName: username.toLowerCase(),
      email,
      hashedPassword: await bcrypt.hash(password, 10),
      invite,
      customLink,
    });
  }

  /**
   * Store a new account, redeem its invite (or count its custom link) and join
   * the communities that names, in one transaction. Whether registering is allowed, and whether the name
   * and email are free, is the caller's to check first.
   */
  async createAccount({
    username,
    displayName,
    email,
    hashedPassword,
    invite,
    customLink,
    identity,
  }: NewAccount): Promise<User> {
    const userCount = await this.databaseService.user.count();
    // The first account on an empty instance becomes its owner, but only when
    // it came in on an invite, as before. Open registration without a code
    // never makes an owner: if an instance were ever left with no users while
    // open, the first passer-by would otherwise own it. Neither does the
    // provider: an owner can't be made from outside. A custom link is not an
    // invite, so it never makes one either.
    const firstUser = userCount === 0 && invite !== null && !identity;
    const role = firstUser ? InstanceRole.OWNER : InstanceRole.USER;
    const verified = firstUser;

    // Epoch bumps from the tx-nested role mutations below are collected here
    // and executed only after the transaction commits (see
    // PermissionsCacheService — bumping pre-commit races concurrent readers).
    const pendingBumps: EpochBump[] = [];

    const { createdUser: user, defaultCommunityIds: joinedCommunityIds } =
      await this.databaseService.$transaction(async (tx) => {
        // Community rows first (order in channel-lock.util). One deleted
        // meanwhile fails the sign-up.
        if (invite) {
          const targets = await tx.instanceInviteDefaultCommunity.findMany({
            where: { inviteId: invite.id },
            select: { communityId: true },
            orderBy: { communityId: 'asc' },
          });
          for (const { communityId } of targets) {
            if (!(await lockCommunityShared(tx, communityId))) {
              throw new NotFoundException('Failed to redeem invite.');
            }
          }
        } else if (customLink) {
          if (!(await lockCommunityShared(tx, customLink.communityId))) {
            throw new NotFoundException('Failed to redeem invite.');
          }
        }

        const createdUser = await tx.user.create({
          data: {
            username: username.toLowerCase(),
            displayName,
            email,
            hashedPassword,
            verified,
            role,
            appearanceSettings: { create: NEW_ACCOUNT_APPEARANCE },
          },
        });
        if (identity) {
          await tx.userIdentity.create({
            data: {
              userId: createdUser.id,
              issuer: identity.issuer,
              subject: identity.subject,
              label: identity.label,
              provenWith: identity.provenWith,
            },
          });
        }

        // An open registration without a code joins no communities: an invite
        // or a custom link is what adds a new user to any.
        let defaultCommunityIds: string[] = [];
        if (invite) {
          const updatedInvite =
            await this.instanceInviteService.redeemInviteWithTx(
              tx,
              invite.code,
              createdUser.id,
            );

          if (!updatedInvite) {
            throw new NotFoundException('Failed to redeem invite.');
          }

          // Add user to default communities specified in the invite
          defaultCommunityIds = updatedInvite.defaultCommunities.map(
            (dc) => dc.communityId,
          );
        } else if (customLink) {
          // False when the link was renamed or turned off since it was read
          if (!(await this.customLinkService.countJoin(tx, customLink))) {
            throw new NotFoundException('Failed to redeem invite.');
          }
          defaultCommunityIds = [customLink.communityId];
        }
        if (defaultCommunityIds.length > 0) {
          await tx.membership.createMany({
            data: defaultCommunityIds.map((communityId) => ({
              userId: createdUser.id,
              communityId,
            })),
          });

          // Assign the Member role in each community. A failure here must
          // fail the sign-up: Postgres has aborted the transaction by then, so
          // swallowing it would commit nothing and still answer 201.
          for (const communityId of defaultCommunityIds) {
            // Assign Member role to the user
            let memberRole =
              await this.communityRolesService.getCommunityMemberRole(
                communityId,
                tx,
              );

            // If Member role doesn't exist for this community, create it
            if (!memberRole) {
              this.logger.log(
                `Member role not found for community ${communityId}, creating it...`,
              );
              await this.communityRolesService.createMemberRoleForCommunity(
                communityId,
                tx,
                pendingBumps,
              );
              memberRole =
                await this.communityRolesService.getCommunityMemberRole(
                  communityId,
                  tx,
                );
            }

            if (memberRole) {
              await this.communityRolesService.assignUserToCommunityRole(
                createdUser.id,
                communityId,
                memberRole.id,
                tx,
                pendingBumps,
              );
              this.logger.log(
                `Assigned Member role to user ${createdUser.id} in community ${communityId}`,
              );
            } else {
              this.logger.error(
                `Failed to create or find member role for community ${communityId}`,
              );
            }
          }
        }

        return { createdUser, defaultCommunityIds };
      });

    // Transaction committed — flush the deferred epoch bumps. On rollback
    // this line is never reached, which is correct (nothing changed in the
    // DB). executeBumps never throws (fail-open, logged).
    await this.permissionsCacheService.executeBumps(pendingBumps);

    // The general channel's member-list row goes in after the commit, one
    // transaction per community: a failed statement there would abort the
    // sign-up's own transaction, and the sign-up is already done without it.
    for (const communityId of joinedCommunityIds) {
      try {
        await this.channelsService.addUserToGeneralChannel(
          communityId,
          user.id,
        );
      } catch (error) {
        this.logger.warn(
          `Failed to add user ${user.id} to general channel in community ${communityId}:`,
          error,
        );
      }
    }

    return user;
  }

  async getInvite(code: string): Promise<InstanceInvite | null> {
    return this.instanceInviteService.validateInviteCode(code);
  }

  async getCustomLink(code: string): Promise<CommunityCustomLink | null> {
    return this.customLinkService.findByName(code);
  }

  async checkForFieldConflicts(
    username?: string,
    email?: string,
  ): Promise<void> {
    const conditions: Prisma.UserWhereInput[] = [];
    if (username)
      // Case-insensitive on purpose (an older row may hold capitals, and the
      // unique index is case-sensitive). Prisma runs this as ILIKE, so the
      // wildcards are escaped.
      conditions.push({
        username: { equals: escapeLikePattern(username), mode: 'insensitive' },
      });
    if (email) conditions.push({ email });

    if (conditions.length === 0) return;

    const existingUser = await this.databaseService.user.findFirst({
      where: {
        OR: conditions,
      },
    });

    if (existingUser) {
      const conflictField =
        existingUser.username.toLowerCase() === username?.toLowerCase()
          ? 'username'
          : 'email';
      throw new ConflictException(
        `A user with this ${conflictField} already exists.`,
      );
    }
  }

  /**
   * Search users by name, for pickers (new DM, add friend).
   *
   * The instance directory is READ_USER's. Everyone else finds the people they
   * share a community with, and anyone whose exact username they already know
   * (GET /users/username/:name answers that anyway).
   *
   * `communityId` leaves out that community's members, which says who is in
   * it: only for READ_USER holders and its own members.
   */
  async searchUsers(
    query: string | undefined,
    communityId: string | undefined,
    limit: number = SEARCH_DEFAULT_LIMIT,
    viewer: { id: string; role: InstanceRole },
  ): Promise<UserEntity[]> {
    const q = (query ?? '').trim();
    const escaped = escapeLikePattern(q);
    const take = Math.min(Math.max(limit, 1), SEARCH_MAX_LIMIT);
    const nameMatches: Prisma.UserWhereInput = {
      OR: [
        { username: { contains: escaped, mode: 'insensitive' } },
        { displayName: { contains: escaped, mode: 'insensitive' } },
      ],
    };

    const readsDirectory =
      viewer.role === InstanceRole.OWNER ||
      (await this.permissionsService.verifyActionsForUserAndResource(
        viewer.id,
        undefined,
        RbacResourceType.INSTANCE,
        [RbacActions.READ_USER],
      ));

    const whereClause: Prisma.UserWhereInput = {};
    if (readsDirectory) {
      Object.assign(whereClause, nameMatches);
    } else {
      if (!q) return [];
      const memberships = await this.databaseService.membership.findMany({
        where: { userId: viewer.id },
        select: { communityId: true },
      });
      const viewerCommunities = memberships.map((m) => m.communityId);
      if (communityId && !viewerCommunities.includes(communityId)) {
        throw new ForbiddenException(
          'You can only search within your own communities',
        );
      }
      whereClause.OR = [
        {
          AND: [
            nameMatches,
            {
              memberships: { some: { communityId: { in: viewerCommunities } } },
            },
          ],
        },
        { username: { equals: q.toLowerCase() } },
      ];
    }

    // If communityId is provided, filter to users who are NOT already members
    if (communityId) {
      whereClause.NOT = {
        memberships: {
          some: {
            communityId: communityId,
          },
        },
      };
    }

    const users = await this.databaseService.user.findMany({
      where: whereClause,
      select: PUBLIC_USER_SELECT,
      take,
      orderBy: { username: 'asc' },
    });

    return users.map((u) => new UserEntity(u));
  }

  async updateProfile(
    userId: string,
    updateProfileDto: UpdateProfileDto,
  ): Promise<UserEntity> {
    // The longer timeout: a bulk delete can hold the user's row for longer than
    // the default 5 s
    const updatedUser = await this.databaseService.$transaction(async (tx) => {
      // One profile update at a time, so each sees the pictures it replaces
      await tx.$queryRaw`
        SELECT "id" FROM "User" WHERE "id" = ${userId} FOR NO KEY UPDATE`;
      const user = await tx.user.findUnique({ where: { id: userId } });
      if (!user) {
        throw new NotFoundException('User not found');
      }

      const replaced: string[] = [];
      // Clients may resend the current value, so only a change is checked.
      for (const [fileId, current, resourceType] of [
        [updateProfileDto.avatar, user.avatarUrl, ResourceType.USER_AVATAR],
        [updateProfileDto.banner, user.bannerUrl, ResourceType.USER_BANNER],
      ] as const) {
        // An omitted field (undefined) leaves the current image alone
        if (fileId === undefined || fileId === current) continue;
        if (current) replaced.push(current);
        if (fileId) {
          // Holds off a release of the new file until this has committed
          await tx.$queryRaw`
            SELECT "id" FROM "File" WHERE "id" = ${fileId} FOR SHARE`;
          await assertOwnFiles(
            tx,
            userId,
            [fileId],
            [resourceType],
            'You can only use images you uploaded',
          );
        }
      }

      const updateData: Prisma.UserUpdateInput = {};

      if (updateProfileDto.displayName !== undefined) {
        updateData.displayName = updateProfileDto.displayName.trim();
      }

      if (updateProfileDto.avatar !== undefined) {
        updateData.avatarFile = updateProfileDto.avatar
          ? { connect: { id: updateProfileDto.avatar } }
          : { disconnect: true };
      }

      if (updateProfileDto.banner !== undefined) {
        updateData.bannerFile = updateProfileDto.banner
          ? { connect: { id: updateProfileDto.banner } }
          : { disconnect: true };
      }

      if (updateProfileDto.bio !== undefined) {
        updateData.bio = updateProfileDto.bio.trim() || null;
      }

      if (updateProfileDto.status !== undefined) {
        updateData.status = updateProfileDto.status.trim() || null;
        updateData.statusUpdatedAt = new Date();
      }

      const updated = await tx.user.update({
        where: { id: userId },
        data: updateData,
      });

      // After the update, so this user's row no longer counts as a use. Only
      // their own uploads.
      if (replaced.length > 0) {
        await releaseUnusedProfilePictures(
          tx,
          Prisma.sql`f."id" IN (${Prisma.join(replaced)})
            AND f."uploadedById" = ${userId}`,
        );
      }

      return updated;
    }, BULK_DELETE_TRANSACTION);

    this.eventEmitter.emit(RoomEvents.USER_PROFILE_UPDATED, {
      userId,
      displayName: updatedUser.displayName,
      avatarUrl: updatedUser.avatarUrl,
      bannerUrl: updatedUser.bannerUrl,
      bio: updatedUser.bio,
    });

    return new UserEntity(updatedUser);
  }

  // ============================================
  // Admin User Management Methods
  // ============================================

  /**
   * Get all users with admin-level details (includes ban status)
   */
  async findAllAdmin(
    limit: number = 50,
    continuationToken?: string,
    filters?: {
      banned?: boolean;
      role?: InstanceRole;
      search?: string;
    },
  ): Promise<{ users: AdminUserEntity[]; continuationToken?: string }> {
    const whereClause: Prisma.UserWhereInput = {};

    if (filters?.banned !== undefined) {
      whereClause.banned = filters.banned;
    }

    if (filters?.role) {
      whereClause.role = filters.role;
    }

    if (filters?.search) {
      const escaped = escapeLikePattern(filters.search);
      whereClause.OR = [
        { username: { contains: escaped, mode: 'insensitive' } },
        { email: { contains: escaped, mode: 'insensitive' } },
        { displayName: { contains: escaped, mode: 'insensitive' } },
      ];
    }

    const query = {
      where: whereClause,
      take: limit + 1, // Fetch one extra to determine if there are more
      orderBy: { createdAt: 'desc' as const },
      ...(continuationToken
        ? { cursor: { id: continuationToken }, skip: 1 }
        : {}),
    };

    const users = await this.databaseService.user.findMany(query);
    const hasMore = users.length > limit;
    const resultUsers = hasMore ? users.slice(0, -1) : users;

    return {
      users: await this.toAdminUsers(resultUsers),
      continuationToken: hasMore
        ? resultUsers[resultUsers.length - 1].id
        : undefined,
    };
  }

  /**
   * Update a user's instance role (OWNER/USER).
   *
   * OWNER bypasses every permission check, so only an owner may grant or take
   * it, whatever instance roles the actor holds. The last owner can't be
   * demoted by anyone.
   */
  async updateUserRole(
    targetUserId: string,
    newRole: InstanceRole,
    actingUserId: string,
  ): Promise<AdminUserEntity> {
    const targetUser = await this.findById(targetUserId);
    if (!targetUser) {
      throw new NotFoundException('User not found');
    }

    const changesOwner =
      (targetUser.role === InstanceRole.OWNER) !==
      (newRole === InstanceRole.OWNER);
    if (!changesOwner) return this.toAdminUser(targetUser);

    const actingUser = await this.findById(actingUserId);
    if (actingUser?.role !== InstanceRole.OWNER) {
      throw new ForbiddenException(
        'Only an instance owner can grant or remove the owner role',
      );
    }

    const demoting = newRole !== InstanceRole.OWNER;
    if (demoting) await this.ensureOidcSettingsRow();
    const updatedUser = await this.databaseService.$transaction(async (tx) => {
      // Before the users, the lock order
      if (demoting) await lockOidcSettings(tx);
      // The owners' rows locked: two owners demoting each other go one at a
      // time, so the second sees it would leave nobody.
      const owners = await tx.$queryRaw<{ id: string }[]>`
        SELECT "id" FROM "User" WHERE "role" = 'OWNER' ORDER BY "id" FOR UPDATE`;
      if (
        newRole !== InstanceRole.OWNER &&
        !owners.some((owner) => owner.id !== targetUserId)
      ) {
        throw new ForbiddenException(
          'Cannot demote the last owner. Promote another user first.',
        );
      }
      if (demoting) await this.requireAnotherLinkedOwner(tx, targetUserId);
      return tx.user.update({
        where: { id: targetUserId },
        data: { role: newRole },
      });
    });

    return this.toAdminUser(updatedUser);
  }

  /** So there is a row to lock (lockOidcSettings). */
  private async ensureOidcSettingsRow(): Promise<void> {
    await this.databaseService.oidcSettings.upsert({
      where: { id: 1 },
      create: { id: 1 },
      update: {},
    });
  }

  /**
   * While password sign-in is off, one owner stays connected to the provider:
   * refuses a change that takes the last one away. The caller holds the
   * settings lock.
   */
  private async requireAnotherLinkedOwner(
    tx: Prisma.TransactionClient,
    targetUserId: string,
  ): Promise<void> {
    const instance = await tx.instanceSettings.findFirst();
    if (instance?.passwordSignIn !== false) return;
    const settings = await tx.oidcSettings.findUnique({ where: { id: 1 } });
    if (!settings?.issuer) return;
    const owners = await tx.user.findMany({
      where: linkedOwnersWhere(settings.issuer),
      select: { id: true },
    });
    if (owners.length === 1 && owners[0].id === targetUserId) {
      throw new ForbiddenException(
        'Password sign-in is off and this is the only owner connected to the provider. Connect another owner first, or turn password sign-in on.',
        {
          description: 'Forbidden',
          errorCode: ErrorCode.PASSWORD_SIGN_IN_OFF,
        },
      );
    }
  }

  private async assertMayManageUser(
    actingUserId: string,
    targetUserId: string,
  ): Promise<void> {
    if (actingUserId === targetUserId) return;
    const actor = await this.findById(actingUserId);
    await this.instanceRolesService.assertMayManageUser(
      { id: actingUserId, role: actor?.role ?? InstanceRole.USER },
      targetUserId,
    );
  }

  /**
   * Whether the actor may change how the target signs in: their password or
   * their provider link. Only an owner (or the owner themselves) may for an
   * owner, so instance admins can't take over owner accounts.
   */
  private async assertMayChangeSignIn(
    actingUserId: string,
    target: { id: string; role: InstanceRole },
    ownerRefusal: string,
  ): Promise<void> {
    if (target.role === InstanceRole.OWNER && target.id !== actingUserId) {
      const actingUser = await this.findById(actingUserId);
      if (actingUser?.role !== InstanceRole.OWNER) {
        throw new ForbiddenException(ownerRefusal);
      }
    }
    await this.assertMayManageUser(actingUserId, target.id);
  }

  /** `linked` is about the provider set up now. */
  private async toAdminUsers(users: User[]): Promise<AdminUserEntity[]> {
    const settings = await this.databaseService.oidcSettings.findUnique({
      where: { id: 1 },
      select: { issuer: true },
    });
    const links = settings?.issuer
      ? await this.databaseService.userIdentity.findMany({
          where: {
            userId: { in: users.map((user) => user.id) },
            issuer: settings.issuer,
          },
          select: { userId: true },
        })
      : [];
    const linked = new Set(links.map((link) => link.userId));
    return users.map(
      (user) => new AdminUserEntity({ ...user, linked: linked.has(user.id) }),
    );
  }

  private async toAdminUser(user: User): Promise<AdminUserEntity> {
    const [admin] = await this.toAdminUsers([user]);
    return admin;
  }

  /**
   * Ban or unban a user
   */
  async setBanStatus(
    targetUserId: string,
    banned: boolean,
    actingUserId: string,
  ): Promise<AdminUserEntity> {
    const targetUser = await this.findById(targetUserId);
    if (!targetUser) {
      throw new NotFoundException('User not found');
    }

    // Cannot ban yourself
    if (targetUserId === actingUserId) {
      throw new ForbiddenException('Cannot ban yourself');
    }

    // Cannot ban an OWNER
    if (targetUser.role === InstanceRole.OWNER) {
      throw new ForbiddenException('Cannot ban an instance owner');
    }

    await this.assertMayManageUser(actingUserId, targetUserId);

    const updatedUser = await this.databaseService.user.update({
      where: { id: targetUserId },
      data: {
        banned,
        bannedAt: banned ? new Date() : null,
        bannedById: banned ? actingUserId : null,
      },
    });

    // Authentication rejects banned users from now on; end the live sockets
    // and stop pushing message previews to their devices
    if (banned) {
      await this.databaseService.pushSubscription.deleteMany({
        where: { userId: targetUserId },
      });
      this.sessionRevocationService.endAllUserSockets(
        targetUserId,
        'ACCOUNT_BANNED',
      );
    }

    return this.toAdminUser(updatedUser);
  }

  /**
   * Hash a password for storing (bcrypt). It is slow, so call it before a
   * transaction takes locks (resetPasswordAndRevokeSessions).
   */
  async hashPassword(password: string): Promise<HashedPassword> {
    return hashPassword(password);
  }

  /**
   * Core password reset logic shared by the admin override
   * (`setUserPassword`) and the self-service email flow
   * (`PasswordResetService`): updates the user's password, and revokes all
   * of their refresh tokens so sessions can no longer be renewed.
   *
   * Accepts an explicit transaction client so callers can atomically pair
   * this with other writes (e.g. marking a password-reset token as used).
   * Once the transaction commits, callers must call
   * `SessionRevocationService.revokeAllUserSessions(userId, 'PASSWORD_CHANGED')`
   * to revoke the outstanding access tokens and disconnect the sockets.
   * @param hashedPassword - The new password, hashed (hashPassword) before
   *   the transaction: nothing waits on its locks through bcrypt
   */
  async resetPasswordAndRevokeSessions(
    userId: string,
    hashedPassword: HashedPassword,
    tx: Prisma.TransactionClient,
  ): Promise<User> {
    return replacePassword(tx, userId, hashedPassword);
  }

  /**
   * Set a new password for a user (admin override for forgetful users).
   * Ends all of the user's sessions: refresh tokens deleted, access tokens
   * revoked, sockets disconnected.
   */
  async setUserPassword(
    targetUserId: string,
    newPassword: string,
    actingUserId: string,
  ): Promise<AdminUserEntity> {
    const targetUser = await this.findById(targetUserId);
    if (!targetUser) {
      throw new NotFoundException('User not found');
    }

    await this.assertMayChangeSignIn(
      actingUserId,
      targetUser,
      "Only an instance owner can reset another owner's password",
    );

    const hashedPassword = await this.hashPassword(newPassword);
    const updatedUser = await this.databaseService.$transaction((tx) =>
      this.resetPasswordAndRevokeSessions(targetUserId, hashedPassword, tx),
    );
    await this.sessionRevocationService.revokeAllUserSessions(
      targetUserId,
      'PASSWORD_CHANGED',
    );
    // As after an emailed reset: failed attempts at the old password no
    // longer count against the new one
    await this.attemptLimiter.clearGroup(
      loginFailureGroup(targetUser.username),
    );

    this.logger.log(
      `Password reset for user ${targetUserId} by admin ${actingUserId}; all refresh tokens revoked`,
    );

    return this.toAdminUser(updatedUser);
  }

  /**
   * Remove an account's links to the sign-in provider (admin action), with the
   * guards of the password override. Ends all of the user's sessions.
   */
  async removeProviderLink(
    targetUserId: string,
    actingUserId: string,
  ): Promise<AdminUserEntity> {
    const targetUser = await this.findById(targetUserId);
    if (!targetUser) {
      throw new NotFoundException('User not found');
    }
    await this.assertMayChangeSignIn(
      actingUserId,
      targetUser,
      "Only an instance owner can remove another owner's provider link",
    );

    // An owner removing their own link with passwords off could not get back
    // in, and the last owner's link is the way back in for everyone
    const ownerLink = targetUser.role === InstanceRole.OWNER;
    const ownLink = ownerLink && targetUserId === actingUserId;
    if (ownerLink) await this.ensureOidcSettingsRow();
    await this.databaseService.$transaction(async (tx) => {
      if (ownerLink) {
        // Before reading the switch, as `unlink` does
        await lockOidcSettings(tx);
        const instance = await tx.instanceSettings.findFirst();
        if (ownLink && instance?.passwordSignIn === false) {
          throw new ForbiddenException(
            "You can't remove your own provider link while password sign-in is off",
            {
              description: 'Forbidden',
              errorCode: ErrorCode.PASSWORD_SIGN_IN_OFF,
            },
          );
        }
        await this.requireAnotherLinkedOwner(tx, targetUserId);
      }
      await removeProviderLinks(tx, targetUserId);
    });
    await this.sessionRevocationService.revokeAllUserSessions(
      targetUserId,
      'SESSION_REVOKED',
    );

    this.logger.log(
      `Provider link of user ${targetUserId} removed by admin ${actingUserId}; all refresh tokens revoked`,
    );

    return this.toAdminUser(targetUser);
  }

  /**
   * Delete a user account (admin action)
   */
  async deleteUser(targetUserId: string, actingUserId: string): Promise<void> {
    const targetUser = await this.findById(targetUserId);
    if (!targetUser) {
      throw new NotFoundException('User not found');
    }

    // Cannot delete yourself
    if (targetUserId === actingUserId) {
      throw new ForbiddenException(
        'Cannot delete your own account through admin panel',
      );
    }

    // Cannot delete an OWNER
    if (targetUser.role === InstanceRole.OWNER) {
      throw new ForbiddenException('Cannot delete an instance owner');
    }

    await this.assertMayManageUser(actingUserId, targetUserId);

    // The cascade removes their friend requests silently: read them first
    const pendingRequests = await this.databaseService.friendship.findMany({
      where: {
        status: FriendshipStatus.PENDING,
        OR: [{ userAId: targetUserId }, { userBId: targetUserId }],
      },
      select: { id: true, userAId: true, userBId: true, status: true },
    });

    // Delete user and cascade will handle related records. Their own files
    // (avatar, banner, clips) would cascade too, so release those first.
    await this.databaseService.$transaction(async (tx) => {
      // The account first, like every delete that changes storage use
      await tx.$queryRaw`
        SELECT "id" FROM "User" WHERE "id" = ${targetUserId} FOR UPDATE`;
      await releaseOwnedFiles(tx, { userId: targetUserId });
      // Memberships before invites (channel-lock.util): a community deletion
      // holds the former while it asks for the latter
      await tx.$queryRaw`
        SELECT count(*)::int FROM (
          SELECT "id" FROM "Membership" WHERE "userId" = ${targetUserId}
          ORDER BY "id" FOR UPDATE
        ) locked`;
      // Before the delete, which clears the invites' creator
      await disableInvitesOfAccount(tx, targetUserId);
      await tx.user.delete({ where: { id: targetUserId } });
    }, BULK_DELETE_TRANSACTION);

    // As a block does: the other person's list refetches, its alert goes
    for (const { id, userAId, userBId, status } of pendingRequests) {
      this.eventEmitter.emit(
        friendshipRemovedEvent({ status, userAId }, targetUserId),
        { friendshipId: id, userAId, userBId, actorId: targetUserId },
      );
    }

    // Authentication rejects the deleted user; end the live sockets
    this.sessionRevocationService.endAllUserSockets(
      targetUserId,
      'ACCOUNT_DELETED',
    );
    await this.sessionRevocationService.forgetAccount(targetUserId);
  }

  /**
   * Get a single user with admin-level details
   */
  async findByIdAdmin(userId: string): Promise<AdminUserEntity | null> {
    const user = await this.findById(userId);
    if (!user) {
      return null;
    }
    return this.toAdminUser(user);
  }

  // ============================================
  // User Blocking Methods
  // ============================================

  /**
   * Block a user. As Discord does, blocking also ends any friendship and
   * clears any pending friend request between the two, in either direction,
   * in the same transaction as the block. Each removed row is announced with
   * the event its own remove path emits (removed, cancelled, declined), so
   * both people's friends lists refetch.
   */
  async blockUser(blockerId: string, blockedId: string): Promise<void> {
    if (blockerId === blockedId) {
      throw new ForbiddenException('Cannot block yourself');
    }

    const blockedUser = await this.findById(blockedId);
    if (!blockedUser) {
      throw new NotFoundException('User to block not found');
    }

    // One transaction under the pair's lock (the same lock a friend request takes): the block and the cleanup are
    // atomic, and no request between the two can slip in between them. Blocking again is a no-op for the block row
    // (skipDuplicates, so concurrent blocks don't hit P2002) but still clears any friendship left over from before
    // blocking ended friendships.
    const removed = await this.databaseService.$transaction(async (tx) => {
      await lockUserPair(tx, blockerId, blockedId);
      await tx.userBlock.createMany({
        data: [{ blockerId, blockedId }],
        skipDuplicates: true,
      });
      const between = {
        OR: [
          { userAId: blockerId, userBId: blockedId },
          { userAId: blockedId, userBId: blockerId },
        ],
      };
      const friendships = await tx.friendship.findMany({ where: between });
      if (friendships.length > 0) {
        await tx.friendship.deleteMany({
          where: { id: { in: friendships.map((friendship) => friendship.id) } },
        });
      }
      return friendships;
    });

    for (const friendship of removed) {
      this.eventEmitter.emit(friendshipRemovedEvent(friendship, blockerId), {
        friendshipId: friendship.id,
        userAId: friendship.userAId,
        userBId: friendship.userBId,
        actorId: blockerId,
      });
    }
    this.announceBlocksChanged(blockerId, blockedId, true);
  }

  /**
   * Unblock a user
   */
  async unblockUser(blockerId: string, blockedId: string): Promise<void> {
    await this.databaseService.userBlock.deleteMany({
      where: { blockerId, blockedId },
    });
    this.announceBlocksChanged(blockerId, blockedId, false);
  }

  /**
   * Tells the blocker's own sessions (their other devices too) that their block list changed.
   * Only the blocker hears it: the user blocked or unblocked is never told.
   */
  private announceBlocksChanged(
    blockerId: string,
    blockedUserId: string,
    blocked: boolean,
  ): void {
    const event: UserBlocksChangedEvent = {
      blockerId,
      blockedUserId,
      blocked,
    };
    this.eventEmitter.emit(RoomEvents.USER_BLOCKS_CHANGED, event);
  }

  /**
   * Get list of users blocked by a user
   */
  async getBlockedUsers(userId: string): Promise<UserEntity[]> {
    const blocks = await this.databaseService.userBlock.findMany({
      where: { blockerId: userId },
      include: { blocked: { select: PUBLIC_USER_SELECT } },
    });

    return blocks.map((block) => new UserEntity(block.blocked));
  }

  /**
   * Check if a user is blocked by another user
   */
  async isUserBlocked(blockerId: string, blockedId: string): Promise<boolean> {
    const block = await this.databaseService.userBlock.findUnique({
      where: {
        blockerId_blockedId: { blockerId, blockedId },
      },
    });

    return !!block;
  }
}
