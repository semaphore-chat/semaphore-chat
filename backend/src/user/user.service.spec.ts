import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { UserService } from './user.service';
import { DatabaseService } from '@/database/database.service';
import {
  InviteService,
  type InstanceInviteWithRelations,
} from '@/invite/invite.service';
import { CustomLinkService } from '@/invite/custom-link.service';
import { ChannelsService } from '@/channels/channels.service';
import { CommunityRolesService } from '@/roles/community-roles.service';
import { PermissionsCacheService } from '@/roles/permissions-cache.service';
import { SessionRevocationService } from '@/auth/session-revocation.service';
import { InstanceRolesService } from '@/roles/instance-roles.service';
import { InstanceService } from '@/instance/instance.service';
import {
  ConflictException,
  ForbiddenException,
  NotFoundException,
} from '@nestjs/common';
import {
  InstanceRole,
  type InstanceSettings,
  RegistrationMode,
} from '@prisma/client';
import { PermissionsService } from '@/roles/permissions.service';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { userPairLockKey } from '@/common/utils/user-pair-lock.util';
import * as bcrypt from 'bcrypt';
import { instanceToPlain } from 'class-transformer';
import {
  createMockDatabase,
  UserFactory,
  InstanceInviteFactory,
  RoleFactory,
} from '@/test-utils';

import {
  AuthAttemptLimiter,
  loginFailureGroup,
} from '@/auth/auth-attempt-limiter.service';

jest.mock('bcrypt');

function instanceSettings(
  registrationMode: RegistrationMode = RegistrationMode.INVITE_ONLY,
): InstanceSettings {
  return {
    id: 'instance-settings-1',
    name: 'Test Instance',
    description: null,
    registrationMode,
    createdAt: new Date(0),
    updatedAt: new Date(0),
    defaultStorageQuotaBytes: BigInt(53687091200),
    maxFileSizeBytes: BigInt(524288000),
    vapidPublicKey: null,
    vapidPrivateKey: null,
    vapidSubject: null,
    passwordSignIn: true,
    deviceLinkSignIn: true,
    encryptedDms: false,
  };
}

function inviteWithCommunities(
  communityIds: string[] = [],
): InstanceInviteWithRelations {
  const invite = InstanceInviteFactory.build();
  return {
    ...invite,
    defaultCommunities: communityIds.map((communityId, index) => ({
      id: `default-community-${index}`,
      inviteId: invite.id,
      communityId,
    })),
    usages: [],
  };
}

describe('UserService', () => {
  let service: UserService;
  let mockDatabase: ReturnType<typeof createMockDatabase>;
  let inviteService: Mocked<InviteService>;
  let customLinkService: Mocked<CustomLinkService>;
  let channelsService: Mocked<ChannelsService>;
  let communityRolesService: Mocked<CommunityRolesService>;
  let permissionsCacheService: Mocked<PermissionsCacheService>;
  let sessionRevocationService: Mocked<SessionRevocationService>;
  let instanceRolesService: Mocked<InstanceRolesService>;
  let instanceService: Mocked<InstanceService>;
  let permissionsService: Mocked<PermissionsService>;
  let attemptLimiter: Mocked<AuthAttemptLimiter>;

  beforeEach(async () => {
    mockDatabase = createMockDatabase();
    mockDatabase.userIdentity.findMany.mockResolvedValue([]);
    mockDatabase.instanceInviteDefaultCommunity.findMany.mockResolvedValue([]);
    mockDatabase.file.count.mockImplementation(
      ({ where }: { where: { id: { in: string[] } } }) =>
        Promise.resolve(where.id.in.length),
    );

    const { unit, unitRef } = await TestBed.solitary(UserService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .compile();

    service = unit;
    inviteService = unitRef.get(InviteService);
    customLinkService = unitRef.get(CustomLinkService);
    channelsService = unitRef.get(ChannelsService);
    communityRolesService = unitRef.get(CommunityRolesService);
    permissionsCacheService = unitRef.get(PermissionsCacheService);
    sessionRevocationService = unitRef.get(SessionRevocationService);
    instanceRolesService = unitRef.get(InstanceRolesService);
    instanceService = unitRef.get(InstanceService);
    permissionsService = unitRef.get(PermissionsService);
    attemptLimiter = unitRef.get(AuthAttemptLimiter);

    // Existing tests exercise the historical invite-only flow.
    instanceService.getSettings.mockResolvedValue(instanceSettings());

    // Mock bcrypt
    (bcrypt.hash as jest.Mock).mockResolvedValue('hashed-password');
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('findByUsername', () => {
    it('should find user by username', async () => {
      const user = UserFactory.build({ username: 'testuser' });
      mockDatabase.user.findUnique.mockResolvedValue(user);

      const result = await service.findByUsername('testuser');

      expect(result).toEqual(user);
      expect(mockDatabase.user.findUnique).toHaveBeenCalledWith({
        where: { username: 'testuser' },
      });
    });

    it('should return null when user not found', async () => {
      mockDatabase.user.findUnique.mockResolvedValue(null);

      const result = await service.findByUsername('nonexistent');

      expect(result).toBeNull();
    });
  });

  describe('findById', () => {
    it('should find user by id', async () => {
      const user = UserFactory.build();
      mockDatabase.user.findUnique.mockResolvedValue(user);

      const result = await service.findById(user.id);

      expect(result).toEqual(user);
      expect(mockDatabase.user.findUnique).toHaveBeenCalledWith({
        where: { id: user.id },
      });
    });

    it('should return null when user not found', async () => {
      mockDatabase.user.findUnique.mockResolvedValue(null);

      const result = await service.findById('nonexistent-id');

      expect(result).toBeNull();
    });
  });

  describe('checkForFieldConflicts', () => {
    it('should not throw when no conflicts exist', async () => {
      mockDatabase.user.findFirst.mockResolvedValue(null);

      await expect(
        service.checkForFieldConflicts('newuser', 'new@example.com'),
      ).resolves.not.toThrow();
    });

    it('should throw ConflictException when username exists', async () => {
      const existingUser = UserFactory.build({ username: 'existinguser' });
      mockDatabase.user.findFirst.mockResolvedValue(existingUser);

      await expect(
        service.checkForFieldConflicts('existinguser', 'new@example.com'),
      ).rejects.toThrow(ConflictException);
      await expect(
        service.checkForFieldConflicts('existinguser', 'new@example.com'),
      ).rejects.toThrow('A user with this username already exists.');
    });

    it('should escape LIKE wildcards in the username it looks up', async () => {
      mockDatabase.user.findFirst.mockResolvedValue(null);

      await service.checkForFieldConflicts('Alice', undefined);
      // Prisma runs an insensitive `equals` as ILIKE: an unescaped '%' would
      // mean "matches anyone".
      await service.checkForFieldConflicts('%', undefined);

      expect(mockDatabase.user.findFirst).toHaveBeenNthCalledWith(1, {
        where: {
          OR: [{ username: { equals: 'Alice', mode: 'insensitive' } }],
        },
      });
      expect(mockDatabase.user.findFirst).toHaveBeenNthCalledWith(2, {
        where: {
          OR: [{ username: { equals: '\\%', mode: 'insensitive' } }],
        },
      });
    });

    it('should detect username conflict case-insensitively', async () => {
      const existingUser = UserFactory.build({ username: 'alice' });
      mockDatabase.user.findFirst.mockResolvedValue(existingUser);

      await expect(
        service.checkForFieldConflicts('ALICE', undefined),
      ).rejects.toThrow(ConflictException);
      await expect(
        service.checkForFieldConflicts('ALICE', undefined),
      ).rejects.toThrow('A user with this username already exists.');
    });

    it('should throw ConflictException when email exists', async () => {
      const existingUser = UserFactory.build({
        username: 'different',
        email: 'existing@example.com',
      });
      mockDatabase.user.findFirst.mockResolvedValue(existingUser);

      await expect(
        service.checkForFieldConflicts('newuser', 'existing@example.com'),
      ).rejects.toThrow(ConflictException);
      await expect(
        service.checkForFieldConflicts('newuser', 'existing@example.com'),
      ).rejects.toThrow('A user with this email already exists.');
    });
  });

  describe('getInvite', () => {
    it('should validate and return invite code', async () => {
      const invite = InstanceInviteFactory.build();
      inviteService.validateInviteCode.mockResolvedValue(invite as any);

      const result = await service.getInvite(invite.code);

      expect(result).toEqual(invite);
      expect(inviteService.validateInviteCode).toHaveBeenCalledWith(
        invite.code,
      );
    });

    it('should return null for invalid invite', async () => {
      inviteService.validateInviteCode.mockResolvedValue(null);

      const result = await service.getInvite('invalid-code');

      expect(result).toBeNull();
    });
  });

  describe('custom links', () => {
    const link = {
      communityId: 'c1',
      name: 'our-name',
      uses: 0,
      createdAt: new Date(),
      updatedAt: new Date(),
    };
    const mode = (registrationMode: RegistrationMode) =>
      instanceService.getSettings.mockResolvedValue({
        ...instanceSettings(),
        registrationMode,
      });

    beforeEach(() => {
      mockDatabase.$transaction.mockImplementation((cb: any) =>
        cb(mockDatabase),
      );
      mockDatabase.$queryRaw.mockResolvedValue([{ id: 'c1' }]);
      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(0);
      mockDatabase.user.create.mockResolvedValue(UserFactory.build());
      inviteService.validateInviteCode.mockReset();
      inviteService.validateInviteCode.mockResolvedValue(null);
      customLinkService.findByName.mockReset();
      customLinkService.findByName.mockResolvedValue(link);
      customLinkService.countJoin.mockReset();
      customLinkService.countJoin.mockResolvedValue(true);
    });

    it('refuses to make an account on an invite-only server', async () => {
      mode(RegistrationMode.INVITE_ONLY);

      await expect(
        service.createUser('our-name', 'walk-in', 'password123'),
      ).rejects.toMatchObject({
        status: 403,
        response: expect.objectContaining({
          errorCode: 'CUSTOM_LINK_NO_SIGN_UP',
        }),
      });
      expect(mockDatabase.user.create).not.toHaveBeenCalled();
    });

    it('refuses on a closed server before looking anything up', async () => {
      mode(RegistrationMode.CLOSED);

      await expect(
        service.createUser('our-name', 'walk-in', 'password123'),
      ).rejects.toThrow('Registration is closed on this server');
      expect(customLinkService.findByName).not.toHaveBeenCalled();
      expect(mockDatabase.user.create).not.toHaveBeenCalled();
    });

    it('registers into that community on an open server, never as owner', async () => {
      mode(RegistrationMode.OPEN);

      await service.createUser('our-name', 'walk-in', 'password123');

      expect(mockDatabase.user.create).toHaveBeenCalledWith({
        data: expect.objectContaining({
          role: InstanceRole.USER,
          verified: false,
        }),
      });
      expect(customLinkService.countJoin).toHaveBeenCalledWith(
        mockDatabase,
        link,
      );
      expect(mockDatabase.membership.createMany).toHaveBeenCalledWith({
        data: [expect.objectContaining({ communityId: 'c1' })],
      });
      expect(inviteService.redeemInviteWithTx).not.toHaveBeenCalled();
    });

    it('fails the sign-up when the link changed meanwhile', async () => {
      mode(RegistrationMode.OPEN);
      customLinkService.countJoin.mockResolvedValue(false);

      await expect(
        service.createUser('our-name', 'walk-in', 'password123'),
      ).rejects.toThrow('Failed to redeem invite.');
      expect(mockDatabase.membership.createMany).not.toHaveBeenCalled();
    });

    it('fails the sign-up when the community is gone', async () => {
      mode(RegistrationMode.OPEN);
      mockDatabase.$queryRaw.mockResolvedValue([]);

      await expect(
        service.createUser('our-name', 'walk-in', 'password123'),
      ).rejects.toThrow('Failed to redeem invite.');
      expect(mockDatabase.user.create).not.toHaveBeenCalled();
    });
  });

  describe('createAccount', () => {
    it('never makes an owner of a provider account', async () => {
      const invite = InstanceInviteFactory.build();
      mockDatabase.user.count.mockResolvedValue(0);
      inviteService.redeemInviteWithTx.mockResolvedValue({
        ...invite,
        defaultCommunities: [],
      } as any);
      mockDatabase.user.create.mockResolvedValue(UserFactory.build());

      await service.createAccount({
        username: 'First',
        displayName: 'First Person',
        hashedPassword: null,
        invite: invite,
        identity: { issuer: 'https://id.test', subject: 'sub-1' },
      });

      expect(mockDatabase.user.create).toHaveBeenCalledWith({
        data: expect.objectContaining({
          username: 'first',
          displayName: 'First Person',
          hashedPassword: null,
          role: InstanceRole.USER,
          verified: false,
          appearanceSettings: {
            create: { darkTheme: 'blue-hour', lightTheme: 'fresh-paint' },
          },
        }),
      });
      expect(mockDatabase.userIdentity.create).toHaveBeenCalledWith({
        data: expect.objectContaining({
          issuer: 'https://id.test',
          subject: 'sub-1',
        }),
      });
    });
  });

  describe('createUser', () => {
    it('refuses while password sign-in is off', async () => {
      instanceService.getSettings.mockResolvedValue({
        ...instanceSettings(),
        passwordSignIn: false,
      });

      await expect(
        service.createUser('invite-code', 'user', 'password'),
      ).rejects.toMatchObject({
        response: expect.objectContaining({
          errorCode: 'PASSWORD_SIGN_IN_OFF',
        }),
      });
      expect(mockDatabase.user.create).not.toHaveBeenCalled();
    });

    it('should create first user as OWNER', async () => {
      const invite = InstanceInviteFactory.build();
      const newUser = UserFactory.build({
        username: 'firstowner',
        role: InstanceRole.OWNER,
        verified: true,
      });

      mockDatabase.user.findFirst.mockResolvedValue(null); // No conflicts
      mockDatabase.user.count.mockResolvedValue(0); // First user
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue({
        ...invite,
        defaultCommunities: [],
      } as any);
      mockDatabase.user.create.mockResolvedValue(newUser);

      const result = await service.createUser(
        'invite-code',
        'FirstOwner',
        'password123',
      );

      expect(result).toEqual(newUser);

      expect(mockDatabase.user.create).toHaveBeenCalledWith({
        data: expect.objectContaining({
          username: 'firstowner',
          displayName: 'firstowner',
          role: InstanceRole.OWNER,
          verified: true,
          hashedPassword: 'hashed-password',
        }),
      });
    });

    it('should create subsequent users as USER', async () => {
      const invite = InstanceInviteFactory.build();
      const newUser = UserFactory.build({
        username: 'regularuser',
        role: InstanceRole.USER,
        verified: false,
      });

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(5); // Existing users
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue({
        ...invite,
        defaultCommunities: [],
      } as any);
      mockDatabase.user.create.mockResolvedValue(newUser);

      const result = await service.createUser(
        'invite-code',
        'RegularUser',
        'password123',
      );

      expect(result.role).toBe(InstanceRole.USER);
      expect(result.verified).toBe(false);
    });

    it('should hash password with bcrypt', async () => {
      const invite = InstanceInviteFactory.build();
      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(0);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue({
        ...invite,
        defaultCommunities: [],
      } as any);
      mockDatabase.user.create.mockResolvedValue(UserFactory.build());

      await service.createUser('invite-code', 'user', 'mypassword');

      expect(bcrypt.hash).toHaveBeenCalledWith('mypassword', 10);
    });

    it('should throw NotFoundException when invite not found', async () => {
      mockDatabase.user.findFirst.mockResolvedValue(null);
      inviteService.validateInviteCode.mockResolvedValue(null);

      await expect(
        service.createUser('invalid-code', 'user', 'password'),
      ).rejects.toThrow(NotFoundException);
      await expect(
        service.createUser('invalid-code', 'user', 'password'),
      ).rejects.toThrow('No invite found for the provided code.');
    });

    it('should add user to default communities', async () => {
      const communityId1 = 'community-1';
      const communityId2 = 'community-2';
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId: communityId1 },
        { id: 'dc-2', inviteId: invite.id, communityId: communityId2 },
      ];
      const newUser = UserFactory.build();
      const memberRole = RoleFactory.buildMember();

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      channelsService.addUserToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      communityRolesService.assignUserToCommunityRole.mockResolvedValue(
        undefined,
      );

      await service.createUser('invite-code', 'user', 'password');

      expect(mockDatabase.membership.createMany).toHaveBeenCalledWith({
        data: [
          { userId: newUser.id, communityId: communityId1 },
          { userId: newUser.id, communityId: communityId2 },
        ],
      });
    });

    it('should add user to general channel in default communities', async () => {
      const communityId = 'community-123';
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId },
      ];
      const newUser = UserFactory.build();
      const memberRole = RoleFactory.buildMember();

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      channelsService.addUserToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      communityRolesService.assignUserToCommunityRole.mockResolvedValue(
        undefined,
      );

      const order: string[] = [];
      mockDatabase.$transaction.mockImplementation(async (cb: any) => {
        const result = await cb(mockDatabase);
        order.push('commit');
        return result;
      });
      channelsService.addUserToGeneralChannel.mockImplementation(() => {
        order.push('general');
        return Promise.resolve();
      });

      await service.createUser('invite-code', 'user', 'password');

      // After the sign-up committed, in a transaction of its own (no tx arg)
      expect(channelsService.addUserToGeneralChannel).toHaveBeenCalledWith(
        communityId,
        newUser.id,
      );
      expect(order).toEqual(['commit', 'general']);
    });

    it('does not fail the sign-up, nor skip the other communities, when adding to a general channel fails', async () => {
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId: 'c-1' },
        { id: 'dc-2', inviteId: invite.id, communityId: 'c-2' },
      ];
      const newUser = UserFactory.build();
      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        RoleFactory.buildMember(),
      );
      channelsService.addUserToGeneralChannel
        .mockRejectedValueOnce(new Error('deadlock'))
        .mockResolvedValueOnce(undefined);

      const result = await service.createUser(
        'invite-code',
        'user',
        'password',
      );

      expect(result).toEqual(newUser);
      expect(channelsService.addUserToGeneralChannel).toHaveBeenCalledTimes(2);
    });

    it('adds nobody to a general channel when the sign-up transaction fails', async () => {
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId: 'c-1' },
      ];
      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(UserFactory.build());
      communityRolesService.getCommunityMemberRole.mockRejectedValue(
        new Error('Role error'),
      );

      await expect(
        service.createUser('invite-code', 'user', 'password'),
      ).rejects.toThrow('Role error');
      expect(channelsService.addUserToGeneralChannel).not.toHaveBeenCalled();
    });

    it('should assign Member role to user in default communities', async () => {
      const communityId = 'community-123';
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId },
      ];
      const newUser = UserFactory.build();
      const memberRole = RoleFactory.buildMember();

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      channelsService.addUserToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      communityRolesService.assignUserToCommunityRole.mockResolvedValue(
        undefined,
      );

      await service.createUser('invite-code', 'user', 'password');

      expect(
        communityRolesService.assignUserToCommunityRole,
      ).toHaveBeenCalledWith(
        newUser.id,
        communityId,
        memberRole.id,
        expect.anything(),
        expect.any(Array),
      );
    });

    it('should create Member role if it does not exist', async () => {
      const communityId = 'community-123';
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId },
      ];
      const newUser = UserFactory.build();
      const memberRole = RoleFactory.buildMember();

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      channelsService.addUserToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole
        .mockResolvedValueOnce(null) // First call returns null
        .mockResolvedValueOnce(memberRole); // Second call returns created role
      communityRolesService.createMemberRoleForCommunity.mockResolvedValue(
        'role-id-123',
      );
      communityRolesService.assignUserToCommunityRole.mockResolvedValue(
        undefined,
      );

      await service.createUser('invite-code', 'user', 'password');

      expect(
        communityRolesService.createMemberRoleForCommunity,
      ).toHaveBeenCalledWith(communityId, expect.anything(), expect.any(Array));
    });

    it('should not fail user creation if general channel addition fails', async () => {
      const communityId = 'community-123';
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId },
      ];
      const newUser = UserFactory.build();
      const memberRole = RoleFactory.buildMember();

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      channelsService.addUserToGeneralChannel.mockRejectedValue(
        new Error('Channel error'),
      );
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      communityRolesService.assignUserToCommunityRole.mockResolvedValue(
        undefined,
      );

      const result = await service.createUser(
        'invite-code',
        'user',
        'password',
      );

      expect(result).toEqual(newUser);
    });

    it('fails the sign-up if the Member role assignment fails (no false success)', async () => {
      const communityId = 'community-123';
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId },
      ];
      const newUser = UserFactory.build();

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      channelsService.addUserToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockRejectedValue(
        new Error('Role error'),
      );

      await expect(
        service.createUser('invite-code', 'user', 'password'),
      ).rejects.toThrow('Role error');
    });

    it('flushes deferred epoch bumps only after the transaction commits', async () => {
      const communityId = 'community-123';
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId },
      ];
      const newUser = UserFactory.build();
      const memberRole = RoleFactory.buildMember();
      const order: string[] = [];

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      channelsService.addUserToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      // The (mocked) tx-nested role mutation records its bump on the
      // collector the service passes in, like the real implementation does.
      communityRolesService.assignUserToCommunityRole.mockImplementation(((
        userId: string,
        _communityId: string,
        _roleId: string,
        _tx: unknown,
        bumps: any[],
      ) => {
        bumps.push({ kind: 'user', userId });
        return Promise.resolve();
      }) as any);

      mockDatabase.$transaction.mockImplementation(async (cb: any) => {
        const result = await cb(mockDatabase);
        order.push('commit');
        return result;
      });
      permissionsCacheService.executeBumps.mockImplementation(() => {
        order.push('flush-bumps');
        return Promise.resolve();
      });

      const result = await service.createUser(
        'invite-code',
        'user',
        'password',
      );

      expect(result).toEqual(newUser);
      // Bumps must flush strictly AFTER the transaction resolves (commit).
      expect(order).toEqual(['commit', 'flush-bumps']);
      expect(permissionsCacheService.executeBumps).toHaveBeenCalledWith([
        { kind: 'user', userId: newUser.id },
      ]);
      expect(permissionsCacheService.bumpUserEpoch).not.toHaveBeenCalled();
    });

    it('does not flush epoch bumps when the transaction rolls back', async () => {
      const communityId = 'community-123';
      const invite = InstanceInviteFactory.build();
      (invite as any).defaultCommunities = [
        { id: 'dc-1', inviteId: invite.id, communityId },
      ];
      const newUser = UserFactory.build();
      const memberRole = RoleFactory.buildMember();

      mockDatabase.user.findFirst.mockResolvedValue(null);
      mockDatabase.user.count.mockResolvedValue(1);
      inviteService.validateInviteCode.mockResolvedValue(invite as any);
      inviteService.redeemInviteWithTx.mockResolvedValue(invite as any);
      mockDatabase.user.create.mockResolvedValue(newUser);
      channelsService.addUserToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      communityRolesService.assignUserToCommunityRole.mockImplementation(((
        userId: string,
        _communityId: string,
        _roleId: string,
        _tx: unknown,
        bumps: any[],
      ) => {
        bumps.push({ kind: 'user', userId });
        return Promise.resolve();
      }) as any);

      // Simulate a commit failure AFTER the callback (and its bump
      // collection) succeeded — the deferred bumps must never execute.
      mockDatabase.$transaction.mockImplementation(async (cb: any) => {
        await cb(mockDatabase);
        throw new Error('commit failed');
      });

      await expect(
        service.createUser('invite-code', 'user', 'password'),
      ).rejects.toThrow('commit failed');

      expect(permissionsCacheService.executeBumps).not.toHaveBeenCalled();
      expect(permissionsCacheService.bumpUserEpoch).not.toHaveBeenCalled();
    });

    describe('registration mode', () => {
      describe('CLOSED', () => {
        beforeEach(() => {
          instanceService.getSettings.mockResolvedValue(
            instanceSettings(RegistrationMode.CLOSED),
          );
        });

        it('refuses sign-up without a code', async () => {
          await expect(
            service.createUser(undefined, 'user', 'password'),
          ).rejects.toThrow(ForbiddenException);
          await expect(
            service.createUser(undefined, 'user', 'password'),
          ).rejects.toThrow('Registration is closed on this server');
          expect(mockDatabase.user.create).not.toHaveBeenCalled();
        });

        it('refuses sign-up even with a valid code and does not redeem it', async () => {
          inviteService.validateInviteCode.mockResolvedValue(
            inviteWithCommunities(),
          );

          await expect(
            service.createUser('invite-code', 'user', 'password'),
          ).rejects.toThrow('Registration is closed on this server');

          expect(inviteService.validateInviteCode).not.toHaveBeenCalled();
          expect(inviteService.redeemInviteWithTx).not.toHaveBeenCalled();
          expect(mockDatabase.user.create).not.toHaveBeenCalled();
        });
      });

      describe('INVITE_ONLY', () => {
        beforeEach(() => {
          instanceService.getSettings.mockResolvedValue(
            instanceSettings(RegistrationMode.INVITE_ONLY),
          );
        });

        it('refuses sign-up without a code', async () => {
          await expect(
            service.createUser(undefined, 'user', 'password'),
          ).rejects.toThrow(NotFoundException);
          await expect(
            service.createUser(undefined, 'user', 'password'),
          ).rejects.toThrow('No invite found for the provided code.');
          expect(mockDatabase.user.create).not.toHaveBeenCalled();
        });

        it('creates the user and redeems a valid code', async () => {
          const invite = inviteWithCommunities();
          const newUser = UserFactory.build();
          mockDatabase.user.findFirst.mockResolvedValue(null);
          mockDatabase.user.count.mockResolvedValue(2);
          inviteService.validateInviteCode.mockResolvedValue(invite);
          inviteService.redeemInviteWithTx.mockResolvedValue(invite);
          mockDatabase.user.create.mockResolvedValue(newUser);

          const result = await service.createUser(
            'invite-code',
            'user',
            'password',
          );

          expect(result).toEqual(newUser);
          expect(inviteService.redeemInviteWithTx).toHaveBeenCalledWith(
            expect.anything(),
            invite.code,
            newUser.id,
          );
        });

        it('refuses an invalid code', async () => {
          inviteService.validateInviteCode.mockResolvedValue(null);

          await expect(
            service.createUser('bad-code', 'user', 'password'),
          ).rejects.toThrow('No invite found for the provided code.');
          expect(mockDatabase.user.create).not.toHaveBeenCalled();
        });
      });

      describe('OPEN', () => {
        beforeEach(() => {
          instanceService.getSettings.mockResolvedValue(
            instanceSettings(RegistrationMode.OPEN),
          );
        });

        it('never makes an owner of a sign-up without a code, even on an empty instance', async () => {
          const newUser = UserFactory.build();
          mockDatabase.user.findFirst.mockResolvedValue(null);
          mockDatabase.user.count.mockResolvedValue(0);
          mockDatabase.user.create.mockResolvedValue(newUser);

          await service.createUser(undefined, 'user', 'password');

          expect(mockDatabase.user.create).toHaveBeenCalledWith(
            expect.objectContaining({
              data: expect.objectContaining({
                role: InstanceRole.USER,
                verified: false,
              }),
            }),
          );
        });

        it('creates the user without a code and joins no communities', async () => {
          const newUser = UserFactory.build();
          mockDatabase.user.findFirst.mockResolvedValue(null);
          mockDatabase.user.count.mockResolvedValue(3);
          mockDatabase.user.create.mockResolvedValue(newUser);

          const result = await service.createUser(
            undefined,
            'user',
            'password',
          );

          expect(result).toEqual(newUser);
          expect(inviteService.validateInviteCode).not.toHaveBeenCalled();
          expect(inviteService.redeemInviteWithTx).not.toHaveBeenCalled();
          expect(mockDatabase.membership.createMany).not.toHaveBeenCalled();
        });

        it('validates and redeems a given code, joining its communities', async () => {
          const invite = inviteWithCommunities(['community-1']);
          const newUser = UserFactory.build();
          mockDatabase.user.findFirst.mockResolvedValue(null);
          mockDatabase.user.count.mockResolvedValue(3);
          inviteService.validateInviteCode.mockResolvedValue(invite);
          inviteService.redeemInviteWithTx.mockResolvedValue(invite);
          mockDatabase.user.create.mockResolvedValue(newUser);

          await service.createUser('invite-code', 'user', 'password');

          expect(inviteService.validateInviteCode).toHaveBeenCalledWith(
            'invite-code',
          );
          expect(inviteService.redeemInviteWithTx).toHaveBeenCalledWith(
            expect.anything(),
            invite.code,
            newUser.id,
          );
          expect(mockDatabase.membership.createMany).toHaveBeenCalledWith({
            data: [{ userId: newUser.id, communityId: 'community-1' }],
          });
        });

        it('still refuses an invalid code', async () => {
          inviteService.validateInviteCode.mockResolvedValue(null);

          await expect(
            service.createUser('bad-code', 'user', 'password'),
          ).rejects.toThrow('No invite found for the provided code.');
          expect(mockDatabase.user.create).not.toHaveBeenCalled();
        });
      });
    });
  });

  describe('searchUsers', () => {
    const owner = { id: 'owner-1', role: InstanceRole.OWNER };
    const member = { id: 'member-1', role: InstanceRole.USER };
    const nameMatches = {
      OR: [
        { username: { contains: 'test', mode: 'insensitive' } },
        { displayName: { contains: 'test', mode: 'insensitive' } },
      ],
    };

    it('should search the whole directory for an owner', async () => {
      const users = UserFactory.buildMany(3, { username: 'testuser' });
      mockDatabase.user.findMany.mockResolvedValue(users);

      const result = await service.searchUsers(
        'test',
        undefined,
        undefined,
        owner,
      );

      expect(result).toHaveLength(3);
      expect(mockDatabase.user.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: nameMatches,
          select: expect.objectContaining({ id: true, username: true }),
          take: 25,
          orderBy: { username: 'asc' },
        }),
      );
    });

    it('should filter out existing community members', async () => {
      const communityId = 'community-123';
      mockDatabase.user.findMany.mockResolvedValue(UserFactory.buildMany(2));

      await service.searchUsers('test', communityId, undefined, owner);

      expect(mockDatabase.user.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: {
            ...nameMatches,
            NOT: { memberships: { some: { communityId } } },
          },
        }),
      );
    });

    it('should respect a custom limit, up to the cap', async () => {
      mockDatabase.user.findMany.mockResolvedValue([]);

      await service.searchUsers('test', undefined, 10, owner);
      expect(mockDatabase.user.findMany).toHaveBeenLastCalledWith(
        expect.objectContaining({ take: 10 }),
      );

      await service.searchUsers('test', undefined, 100000, owner);
      expect(mockDatabase.user.findMany).toHaveBeenLastCalledWith(
        expect.objectContaining({ take: 50 }),
      );
    });

    it('should scope a member without READ_USER to shared communities', async () => {
      permissionsService.verifyActionsForUserAndResource.mockResolvedValue(
        false,
      );
      mockDatabase.membership.findMany.mockResolvedValue([
        { communityId: 'c1' },
      ]);
      mockDatabase.user.findMany.mockResolvedValue([]);

      await service.searchUsers('test', undefined, 25, member);

      expect(mockDatabase.user.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: {
            OR: [
              {
                AND: [
                  nameMatches,
                  { memberships: { some: { communityId: { in: ['c1'] } } } },
                ],
              },
              { username: { equals: 'test' } },
            ],
          },
        }),
      );
    });

    it('should refuse the community filter outside their communities', async () => {
      permissionsService.verifyActionsForUserAndResource.mockResolvedValue(
        false,
      );
      mockDatabase.membership.findMany.mockResolvedValue([]);

      await expect(
        service.searchUsers('test', 'other', 25, member),
      ).rejects.toThrow(ForbiddenException);
    });

    it('should escape LIKE wildcards in the search term', async () => {
      mockDatabase.user.findMany.mockResolvedValue([]);

      await service.searchUsers('a_b%', undefined, undefined, owner);

      expect(mockDatabase.user.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: {
            OR: [
              { username: { contains: 'a\\_b\\%', mode: 'insensitive' } },
              { displayName: { contains: 'a\\_b\\%', mode: 'insensitive' } },
            ],
          },
        }),
      );
    });

    it('should return nothing for an empty query without READ_USER', async () => {
      permissionsService.verifyActionsForUserAndResource.mockResolvedValue(
        false,
      );

      expect(await service.searchUsers('', undefined, 25, member)).toEqual([]);
      expect(mockDatabase.user.findMany).not.toHaveBeenCalled();
    });
  });

  describe('findAllAdmin', () => {
    it('should escape LIKE wildcards in the admin search term', async () => {
      mockDatabase.user.findMany.mockResolvedValue([]);

      await service.findAllAdmin(50, undefined, { search: 'a_b%' });

      expect(mockDatabase.user.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: {
            OR: [
              { username: { contains: 'a\\_b\\%', mode: 'insensitive' } },
              { email: { contains: 'a\\_b\\%', mode: 'insensitive' } },
              { displayName: { contains: 'a\\_b\\%', mode: 'insensitive' } },
            ],
          },
        }),
      );
    });

    it('loads whole rows, so a last activity that is there is never shown as none', async () => {
      mockDatabase.user.findMany.mockResolvedValue([]);

      await service.findAllAdmin(50);

      const [query] = mockDatabase.user.findMany.mock.calls[0];
      expect(query).not.toHaveProperty('select');
      expect(query).not.toHaveProperty('omit');
    });
  });

  describe('updateProfile', () => {
    it('should update user display name', async () => {
      const user = UserFactory.build();
      const updatedUser = { ...user, displayName: 'New Display Name' };

      mockDatabase.user.findUnique.mockResolvedValue(user);
      mockDatabase.user.update.mockResolvedValue(updatedUser);

      const result = await service.updateProfile(user.id, {
        displayName: '  New Display Name  ',
      });

      expect(result.displayName).toBe('New Display Name');
      expect(mockDatabase.user.update).toHaveBeenCalledWith({
        where: { id: user.id },
        data: { displayName: 'New Display Name' },
      });
    });

    it("rejects an image the user didn't upload", async () => {
      const user = UserFactory.build({ avatarUrl: null });
      mockDatabase.user.findUnique.mockResolvedValue(user);
      mockDatabase.file.count.mockResolvedValue(0);

      await expect(
        service.updateProfile(user.id, { avatar: 'foreign' }),
      ).rejects.toThrow('You can only use images you uploaded');
      expect(mockDatabase.user.update).not.toHaveBeenCalled();
    });

    it('should update user avatar', async () => {
      const user = UserFactory.build();
      const avatarFileId = 'avatar-file-123';
      const updatedUser = { ...user, avatarUrl: avatarFileId };

      mockDatabase.user.findUnique.mockResolvedValue(user);
      mockDatabase.user.update.mockResolvedValue(updatedUser);

      const result = await service.updateProfile(user.id, {
        avatar: avatarFileId,
      });

      expect(result.avatarUrl).toBe(avatarFileId);
      expect(mockDatabase.user.update).toHaveBeenCalledWith({
        where: { id: user.id },
        data: { avatarFile: { connect: { id: avatarFileId } } },
      });
    });

    it('should update user banner', async () => {
      const user = UserFactory.build();
      const bannerFileId = 'banner-file-456';
      const updatedUser = { ...user, bannerUrl: bannerFileId };

      mockDatabase.user.findUnique.mockResolvedValue(user);
      mockDatabase.user.update.mockResolvedValue(updatedUser);

      const result = await service.updateProfile(user.id, {
        banner: bannerFileId,
      });

      expect(result.bannerUrl).toBe(bannerFileId);
      expect(mockDatabase.user.update).toHaveBeenCalledWith({
        where: { id: user.id },
        data: { bannerFile: { connect: { id: bannerFileId } } },
      });
    });

    it('should update multiple profile fields at once', async () => {
      const user = UserFactory.build();
      const updatedUser = {
        ...user,
        displayName: 'New Name',
        avatarUrl: 'avatar-123',
        bannerUrl: 'banner-456',
      };

      mockDatabase.user.findUnique.mockResolvedValue(user);
      mockDatabase.user.update.mockResolvedValue(updatedUser);

      await service.updateProfile(user.id, {
        displayName: 'New Name',
        avatar: 'avatar-123',
        banner: 'banner-456',
      });

      expect(mockDatabase.user.update).toHaveBeenCalledWith({
        where: { id: user.id },
        data: {
          displayName: 'New Name',
          avatarFile: { connect: { id: 'avatar-123' } },
          bannerFile: { connect: { id: 'banner-456' } },
        },
      });
    });

    it('should throw NotFoundException when user not found', async () => {
      mockDatabase.user.findUnique.mockResolvedValue(null);

      await expect(
        service.updateProfile('nonexistent-id', { displayName: 'Test' }),
      ).rejects.toThrow(NotFoundException);
      await expect(
        service.updateProfile('nonexistent-id', { displayName: 'Test' }),
      ).rejects.toThrow('User not found');
    });

    it('should trim whitespace from display name', async () => {
      const user = UserFactory.build();
      mockDatabase.user.findUnique.mockResolvedValue(user);
      mockDatabase.user.update.mockResolvedValue({
        ...user,
        displayName: 'Trimmed',
      });

      await service.updateProfile(user.id, { displayName: '   Trimmed   ' });

      expect(mockDatabase.user.update).toHaveBeenCalledWith({
        where: { id: user.id },
        data: { displayName: 'Trimmed' },
      });
    });
  });

  describe('setUserPassword', () => {
    it('should hash the new password and update the user', async () => {
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue({
        ...target,
        hashedPassword: 'hashed-password',
      });
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 2 });

      const result = await service.setUserPassword(
        target.id,
        'new-password-123',
        'acting-admin-id',
      );

      expect(bcrypt.hash).toHaveBeenCalledWith('new-password-123', 10);
      expect(mockDatabase.user.update).toHaveBeenCalledWith({
        where: { id: target.id },
        data: { hashedPassword: 'hashed-password' },
      });
      expect(result.id).toBe(target.id);
    });

    it('lifts the failed sign-in limits of the account', async () => {
      const target = UserFactory.build({
        role: InstanceRole.USER,
        username: 'Forgetful',
      });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue(target);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await service.setUserPassword(target.id, 'new-password-123', 'admin-id');

      expect(attemptLimiter.clearGroup).toHaveBeenCalledWith(
        loginFailureGroup('forgetful'),
      );
    });

    it('hashes the new password (bcrypt) before the transaction', async () => {
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue(target);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await service.setUserPassword(target.id, 'new-password-123', 'admin-id');

      // The transaction doesn't hold a database connection through it
      expect(
        (bcrypt.hash as jest.Mock).mock.invocationCallOrder[0],
      ).toBeLessThan(mockDatabase.$transaction.mock.invocationCallOrder[0]);
    });

    it('should revoke all refresh tokens for the user', async () => {
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue(target);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 3 });

      await service.setUserPassword(target.id, 'new-password-123', 'admin-id');

      expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: { userId: target.id },
      });
    });

    it('should lock the user against refreshes before deleting the refresh tokens', async () => {
      // A refresh racing the reset either finds its token gone, or commits
      // first and the delete (a later statement) sees its new token
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue(target);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await service.setUserPassword(target.id, 'new-password-123', 'admin-id');

      const [strings, userId] = mockDatabase.$queryRaw.mock.calls[0];
      expect((strings as string[]).join('?')).toMatch(/FOR NO KEY UPDATE/);
      expect(userId).toBe(target.id);
      expect(mockDatabase.$queryRaw.mock.invocationCallOrder[0]).toBeLessThan(
        mockDatabase.refreshToken.deleteMany.mock.invocationCallOrder[0],
      );
    });

    it('should revoke the access tokens and disconnect the sockets after the update', async () => {
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue(target);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await service.setUserPassword(target.id, 'new-password-123', 'admin-id');

      expect(
        sessionRevocationService.revokeAllUserSessions,
      ).toHaveBeenCalledWith(target.id, 'PASSWORD_CHANGED');
    });

    it('should throw NotFoundException when the user does not exist', async () => {
      mockDatabase.user.findUnique.mockResolvedValue(null);

      await expect(
        service.setUserPassword('missing-id', 'new-password-123', 'admin-id'),
      ).rejects.toThrow(NotFoundException);
      expect(mockDatabase.user.update).not.toHaveBeenCalled();
    });

    it('should forbid a non-owner from resetting an owner password', async () => {
      const ownerTarget = UserFactory.buildOwner();
      const actingAdmin = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique
        .mockResolvedValueOnce(ownerTarget)
        .mockResolvedValueOnce(actingAdmin);

      await expect(
        service.setUserPassword(
          ownerTarget.id,
          'new-password-123',
          actingAdmin.id,
        ),
      ).rejects.toThrow(ForbiddenException);
      expect(mockDatabase.user.update).not.toHaveBeenCalled();
      expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
      expect(
        sessionRevocationService.revokeAllUserSessions,
      ).not.toHaveBeenCalled();
    });

    it('should allow an owner to reset another owner password', async () => {
      const ownerTarget = UserFactory.buildOwner({ id: 'owner-target' });
      const actingOwner = UserFactory.buildOwner({ id: 'owner-acting' });
      mockDatabase.user.findUnique
        .mockResolvedValueOnce(ownerTarget)
        .mockResolvedValueOnce(actingOwner);
      mockDatabase.user.update.mockResolvedValue(ownerTarget);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await service.setUserPassword(
        ownerTarget.id,
        'new-password-123',
        actingOwner.id,
      );

      expect(mockDatabase.user.update).toHaveBeenCalled();
    });

    it('should allow an owner to reset their own password', async () => {
      const owner = UserFactory.buildOwner();
      mockDatabase.user.findUnique.mockResolvedValue(owner);
      mockDatabase.user.update.mockResolvedValue(owner);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await service.setUserPassword(owner.id, 'new-password-123', owner.id);

      // Self-reset skips the acting-user role lookup
      expect(mockDatabase.user.findUnique).toHaveBeenCalledTimes(1);
      expect(mockDatabase.user.update).toHaveBeenCalled();
    });

    it('should not leak the password hash in the response', async () => {
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue({
        ...target,
        hashedPassword: 'hashed-password',
      });
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 0 });

      const result = await service.setUserPassword(
        target.id,
        'new-password-123',
        'admin-id',
      );

      // hashedPassword is @Exclude()d by AdminUserEntity on serialization
      // (AdminUserEntity intentionally exposes email to admins, so the
      // stricter expectNoSensitiveUserFields helper doesn't apply here)
      expect(instanceToPlain(result)).not.toHaveProperty('hashedPassword');
    });
  });

  describe('setBanStatus', () => {
    it("should end the user's live sockets when banning", async () => {
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue({ ...target, banned: true });

      await service.setBanStatus(target.id, true, 'admin-id');

      expect(mockDatabase.user.update).toHaveBeenCalledWith({
        where: { id: target.id },
        data: expect.objectContaining({ banned: true }),
      });
      expect(sessionRevocationService.endAllUserSockets).toHaveBeenCalledWith(
        target.id,
        'ACCOUNT_BANNED',
      );
    });

    it('should not touch sockets when unbanning', async () => {
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.update.mockResolvedValue(target);

      await service.setBanStatus(target.id, false, 'admin-id');

      expect(sessionRevocationService.endAllUserSockets).not.toHaveBeenCalled();
    });

    it('should stop where the rank rule refuses', async () => {
      mockDatabase.user.findUnique.mockResolvedValue(UserFactory.build());
      instanceRolesService.assertMayManageUser.mockRejectedValue(
        new ForbiddenException(),
      );

      await expect(
        service.setBanStatus('target-id', true, 'admin-id'),
      ).rejects.toThrow(ForbiddenException);
      await expect(
        service.setBanStatus('target-id', false, 'admin-id'),
      ).rejects.toThrow(ForbiddenException);
      await expect(
        service.setUserPassword('target-id', 'new-password-123', 'admin-id'),
      ).rejects.toThrow(ForbiddenException);
      await expect(service.deleteUser('target-id', 'admin-id')).rejects.toThrow(
        ForbiddenException,
      );

      expect(mockDatabase.user.update).not.toHaveBeenCalled();
      expect(mockDatabase.user.delete).not.toHaveBeenCalled();
      expect(mockDatabase.$transaction).not.toHaveBeenCalled();
    });

    it('should not end sockets when the ban is refused', async () => {
      const owner = UserFactory.buildOwner();
      mockDatabase.user.findUnique.mockResolvedValue(owner);

      await expect(
        service.setBanStatus(owner.id, true, 'admin-id'),
      ).rejects.toThrow(ForbiddenException);
      expect(sessionRevocationService.endAllUserSockets).not.toHaveBeenCalled();
    });
  });

  describe('deleteUser', () => {
    it("should end the deleted user's live sockets", async () => {
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.user.delete.mockResolvedValue(target);
      mockDatabase.friendship.findMany.mockResolvedValue([]);
      mockDatabase.$transaction.mockImplementation((cb: any) =>
        cb(mockDatabase),
      );

      await service.deleteUser(target.id, 'admin-id');

      expect(mockDatabase.user.delete).toHaveBeenCalledWith({
        where: { id: target.id },
      });
      expect(sessionRevocationService.endAllUserSockets).toHaveBeenCalledWith(
        target.id,
        'ACCOUNT_DELETED',
      );
      expect(sessionRevocationService.forgetAccount).toHaveBeenCalledWith(
        target.id,
      );
    });

    it('ends the pending requests in both directions, after the delete', async () => {
      const { unit, unitRef } = await TestBed.solitary(UserService)
        .mock(DatabaseService)
        .final(mockDatabase)
        .compile();
      const eventEmitter: Mocked<EventEmitter2> = unitRef.get(EventEmitter2);
      const target = UserFactory.build({ role: InstanceRole.USER });
      mockDatabase.user.findUnique.mockResolvedValue(target);
      mockDatabase.friendship.findMany.mockResolvedValue([
        { id: 'f-sent', userAId: target.id, userBId: 'bob' },
        { id: 'f-received', userAId: 'carol', userBId: target.id },
      ]);
      const order: string[] = [];
      mockDatabase.user.delete.mockImplementation(() => {
        order.push('delete');
        return Promise.resolve(target);
      });
      eventEmitter.emit.mockImplementation((event) => {
        order.push(String(event));
        return true;
      });

      await unit.deleteUser(target.id, 'admin-id');

      expect(mockDatabase.friendship.findMany).toHaveBeenCalledWith({
        where: {
          status: 'PENDING',
          OR: [{ userAId: target.id }, { userBId: target.id }],
        },
        select: { id: true, userAId: true, userBId: true, status: true },
      });
      expect(order).toEqual([
        'delete',
        RoomEvents.FRIEND_REQUEST_CANCELLED,
        RoomEvents.FRIEND_REQUEST_DECLINED,
      ]);
      expect(eventEmitter.emit).toHaveBeenCalledWith(
        RoomEvents.FRIEND_REQUEST_CANCELLED,
        {
          friendshipId: 'f-sent',
          userAId: target.id,
          userBId: 'bob',
          actorId: target.id,
        },
      );
      expect(eventEmitter.emit).toHaveBeenCalledWith(
        RoomEvents.FRIEND_REQUEST_DECLINED,
        {
          friendshipId: 'f-received',
          userAId: 'carol',
          userBId: target.id,
          actorId: target.id,
        },
      );
    });
  });

  describe('blockUser', () => {
    const BLOCKER = 'user-blocker';
    const BLOCKED = 'user-blocked';
    let eventEmitter: Mocked<EventEmitter2>;
    // The transaction's own client: every write must go through it, none through the service's client.
    let tx: ReturnType<typeof createMockDatabase>;

    const friendship = (
      id: string,
      userAId: string,
      userBId: string,
      status: 'PENDING' | 'ACCEPTED',
    ) => ({ id, userAId, userBId, status, createdAt: new Date() });

    beforeEach(async () => {
      const { unit, unitRef } = await TestBed.solitary(UserService)
        .mock(DatabaseService)
        .final(mockDatabase)
        .compile();
      service = unit;
      eventEmitter = unitRef.get(EventEmitter2);
      tx = createMockDatabase();
      mockDatabase.$transaction.mockImplementation(
        (callback: (client: typeof tx) => unknown) => callback(tx),
      );
      mockDatabase.user.findUnique.mockResolvedValue({ id: BLOCKED });
      tx.$executeRaw.mockResolvedValue(1);
      tx.userBlock.createMany.mockResolvedValue({ count: 1 });
      tx.friendship.findMany.mockResolvedValue([]);
      tx.friendship.deleteMany.mockResolvedValue({ count: 1 });
    });

    const friendEvents = () =>
      eventEmitter.emit.mock.calls.filter(([event]) =>
        String(event).startsWith('friendship.'),
      );

    const expectNoWritesOutsideTheTransaction = () => {
      expect(mockDatabase.userBlock.create).not.toHaveBeenCalled();
      expect(mockDatabase.userBlock.createMany).not.toHaveBeenCalled();
      expect(mockDatabase.friendship.findMany).not.toHaveBeenCalled();
      expect(mockDatabase.friendship.deleteMany).not.toHaveBeenCalled();
    };

    it('takes the pair lock, then blocks and removes the friendship in the transaction, and announces it as removed', async () => {
      tx.friendship.findMany.mockResolvedValue([
        friendship('f-1', BLOCKED, BLOCKER, 'ACCEPTED'),
      ]);

      await service.blockUser(BLOCKER, BLOCKED);

      expect(mockDatabase.$transaction).toHaveBeenCalledTimes(1);
      const [lockSql, lockKey] = tx.$executeRaw.mock.calls[0] as [
        TemplateStringsArray,
        string,
      ];
      expect(lockSql.join('?')).toContain('pg_advisory_xact_lock');
      expect(lockKey).toBe(userPairLockKey(BLOCKER, BLOCKED));
      expect(tx.$executeRaw.mock.invocationCallOrder[0]).toBeLessThan(
        tx.userBlock.createMany.mock.invocationCallOrder[0],
      );
      expect(tx.userBlock.createMany).toHaveBeenCalledWith({
        data: [{ blockerId: BLOCKER, blockedId: BLOCKED }],
        skipDuplicates: true,
      });
      expect(tx.friendship.findMany).toHaveBeenCalledWith({
        where: {
          OR: [
            { userAId: BLOCKER, userBId: BLOCKED },
            { userAId: BLOCKED, userBId: BLOCKER },
          ],
        },
      });
      expect(tx.friendship.deleteMany).toHaveBeenCalledWith({
        where: { id: { in: ['f-1'] } },
      });
      expectNoWritesOutsideTheTransaction();
      expect(friendEvents()).toEqual([
        [
          RoomEvents.FRIEND_REMOVED,
          {
            friendshipId: 'f-1',
            userAId: BLOCKED,
            userBId: BLOCKER,
            actorId: BLOCKER,
          },
        ],
      ]);
    });

    it('clears a request the blocker sent, announced as cancelled', async () => {
      tx.friendship.findMany.mockResolvedValue([
        friendship('f-sent', BLOCKER, BLOCKED, 'PENDING'),
      ]);

      await service.blockUser(BLOCKER, BLOCKED);

      expect(tx.friendship.deleteMany).toHaveBeenCalledWith({
        where: { id: { in: ['f-sent'] } },
      });
      expect(friendEvents().map(([event]) => event)).toEqual([
        RoomEvents.FRIEND_REQUEST_CANCELLED,
      ]);
    });

    it('clears a request the blocker received, announced as declined', async () => {
      tx.friendship.findMany.mockResolvedValue([
        friendship('f-received', BLOCKED, BLOCKER, 'PENDING'),
      ]);

      await service.blockUser(BLOCKER, BLOCKED);

      expect(tx.friendship.deleteMany).toHaveBeenCalledWith({
        where: { id: { in: ['f-received'] } },
      });
      expect(friendEvents().map(([event]) => event)).toEqual([
        RoomEvents.FRIEND_REQUEST_DECLINED,
      ]);
    });

    it('blocks a stranger as before: no friendship deleted, no friend event', async () => {
      await service.blockUser(BLOCKER, BLOCKED);

      expect(tx.userBlock.createMany).toHaveBeenCalledTimes(1);
      expect(tx.friendship.deleteMany).not.toHaveBeenCalled();
      expect(friendEvents()).toEqual([]);
    });

    it('announces nothing when the transaction fails', async () => {
      tx.friendship.findMany.mockResolvedValue([
        friendship('f-1', BLOCKED, BLOCKER, 'ACCEPTED'),
      ]);
      tx.friendship.deleteMany.mockRejectedValue(new Error('db down'));

      await expect(service.blockUser(BLOCKER, BLOCKED)).rejects.toThrow(
        'db down',
      );
      expect(friendEvents()).toEqual([]);
    });

    it('blocking again keeps the one block row and still ends a friendship left from before', async () => {
      // The block exists (from before blocking ended friendships): skipDuplicates inserts nothing.
      tx.userBlock.createMany.mockResolvedValue({ count: 0 });
      tx.friendship.findMany.mockResolvedValue([
        friendship('f-old', BLOCKER, BLOCKED, 'ACCEPTED'),
      ]);

      await service.blockUser(BLOCKER, BLOCKED);

      expect(tx.friendship.deleteMany).toHaveBeenCalledWith({
        where: { id: { in: ['f-old'] } },
      });
      expect(friendEvents().map(([event]) => event)).toEqual([
        RoomEvents.FRIEND_REMOVED,
      ]);
    });

    it('two blocks at once: the second inserts nothing instead of failing on the unique key (no P2002)', async () => {
      tx.userBlock.createMany
        .mockResolvedValueOnce({ count: 1 })
        .mockResolvedValueOnce({ count: 0 });

      await expect(
        Promise.all([
          service.blockUser(BLOCKER, BLOCKED),
          service.blockUser(BLOCKER, BLOCKED),
        ]),
      ).resolves.toEqual([undefined, undefined]);
      expect(tx.userBlock.create).not.toHaveBeenCalled();
      for (const [args] of tx.userBlock.createMany.mock.calls) {
        expect(args).toMatchObject({ skipDuplicates: true });
      }
    });

    it('refuses to block yourself', async () => {
      await expect(service.blockUser(BLOCKER, BLOCKER)).rejects.toThrow(
        'Cannot block yourself',
      );
      expect(mockDatabase.$transaction).not.toHaveBeenCalled();
      expect(eventEmitter.emit).not.toHaveBeenCalled();
    });

    const blockEvents = () =>
      eventEmitter.emit.mock.calls.filter(
        ([event]) => event === RoomEvents.USER_BLOCKS_CHANGED,
      );

    it("announces the block to the blocker's own sessions, naming the blocker, not the blocked user, as the recipient", async () => {
      await service.blockUser(BLOCKER, BLOCKED);

      expect(blockEvents()).toEqual([
        [
          RoomEvents.USER_BLOCKS_CHANGED,
          { blockerId: BLOCKER, blockedUserId: BLOCKED, blocked: true },
        ],
      ]);
    });

    it('announces no block change when the transaction fails', async () => {
      tx.userBlock.createMany.mockRejectedValue(new Error('db down'));

      await expect(service.blockUser(BLOCKER, BLOCKED)).rejects.toThrow(
        'db down',
      );
      expect(blockEvents()).toEqual([]);
    });

    it("announces an unblock to the blocker's own sessions", async () => {
      mockDatabase.userBlock.deleteMany.mockResolvedValue({ count: 1 });

      await service.unblockUser(BLOCKER, BLOCKED);

      expect(mockDatabase.userBlock.deleteMany).toHaveBeenCalledWith({
        where: { blockerId: BLOCKER, blockedId: BLOCKED },
      });
      expect(blockEvents()).toEqual([
        [
          RoomEvents.USER_BLOCKS_CHANGED,
          { blockerId: BLOCKER, blockedUserId: BLOCKED, blocked: false },
        ],
      ]);
    });
  });
});
