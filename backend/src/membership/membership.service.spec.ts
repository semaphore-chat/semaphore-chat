import { TestBed } from '@suites/unit';
import { ServerEvents } from '@semaphore-chat/shared';
import { WebsocketService } from '@/websocket/websocket.service';
import type { Mocked } from '@suites/doubles.jest';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { MembershipService } from './membership.service';
import { DatabaseService } from '@/database/database.service';
import { CommunityService } from '@/community/community.service';
import { CommunityRolesService } from '@/roles/community-roles.service';
import { PermissionsCacheService } from '@/roles/permissions-cache.service';
import { InviteService } from '@/invite/invite.service';
import { CustomLinkService } from '@/invite/custom-link.service';
import type { InstanceInviteWithRelations } from '@/invite/invite.service';
import { MembershipResponseDto } from './dto/membership-response.dto';

import {
  ConflictException,
  ForbiddenException,
  NotFoundException,
  BadRequestException,
} from '@nestjs/common';
import {
  createMockDatabase,
  UserFactory,
  CommunityFactory,
  MembershipFactory,
  RoleFactory,
  InstanceInviteFactory,
  expectNoSensitiveUserFields,
} from '@/test-utils';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { RoomName } from '@/common/utils/room-name.util';
import { PresenceService } from '@/presence/presence.service';

describe('MembershipService', () => {
  let service: MembershipService;
  let mockDatabase: ReturnType<typeof createMockDatabase>;
  let communityService: Mocked<CommunityService>;
  let communityRolesService: Mocked<CommunityRolesService>;
  let eventEmitter: Mocked<EventEmitter2>;
  let permissionsCacheService: Mocked<PermissionsCacheService>;
  let inviteService: Mocked<InviteService>;
  let customLinkService: Mocked<CustomLinkService>;
  let websocketServiceMock: Mocked<WebsocketService>;
  let channelAccessService: Mocked<ChannelAccessService>;
  let presenceService: Mocked<PresenceService>;

  beforeEach(async () => {
    mockDatabase = createMockDatabase();
    // The row locks find their rows
    mockDatabase.$queryRaw.mockResolvedValue([{ id: 'row-1' }]);

    const { unit, unitRef } = await TestBed.solitary(MembershipService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .compile();

    service = unit;
    communityService = unitRef.get(CommunityService);
    communityRolesService = unitRef.get(CommunityRolesService);
    eventEmitter = unitRef.get(EventEmitter2);
    permissionsCacheService = unitRef.get(PermissionsCacheService);
    inviteService = unitRef.get(InviteService);
    customLinkService = unitRef.get(CustomLinkService);
    websocketServiceMock = unitRef.get(WebsocketService);
    channelAccessService = unitRef.get(ChannelAccessService);
    presenceService = unitRef.get(PresenceService);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('create', () => {
    it('should create membership and add user to general channel and assign role', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const createDto = { userId: user.id, communityId: community.id };
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });
      const memberRole = RoleFactory.build({ name: 'Member' });

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.membership.create.mockResolvedValue(membership);
      mockDatabase.channel.findMany.mockResolvedValue([]);
      communityService.addMemberToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      communityRolesService.assignUserToCommunityRole.mockResolvedValue(
        undefined,
      );

      const result = await service.create(createDto);

      expect(result).toBeDefined();
      // Existence check must not fetch sensitive user fields at query level
      expect(mockDatabase.user.findUniqueOrThrow).toHaveBeenCalledWith({
        where: { id: user.id },
        select: { id: true },
      });
      expect(mockDatabase.membership.create).toHaveBeenCalledWith({
        data: {
          userId: user.id,
          communityId: community.id,
        },
      });
      expect(communityService.addMemberToGeneralChannel).toHaveBeenCalledWith(
        community.id,
        user.id,
      );
      expect(communityRolesService.getCommunityMemberRole).toHaveBeenCalledWith(
        community.id,
      );
      expect(
        communityRolesService.assignUserToCommunityRole,
      ).toHaveBeenCalledWith(
        user.id,
        community.id,
        memberRole.id,
        mockDatabase,
        [],
        { skipExisting: true },
      );
      expect(eventEmitter.emit).toHaveBeenCalledWith(
        RoomEvents.MEMBERSHIP_CREATED,
        { userId: user.id, communityId: community.id },
      );
    });

    it('should throw ConflictException when membership already exists', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const createDto = { userId: user.id, communityId: community.id };
      const existingMembership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
      mockDatabase.membership.findUnique.mockResolvedValue(existingMembership);

      await expect(service.create(createDto)).rejects.toThrow(
        ConflictException,
      );
      await expect(service.create(createDto)).rejects.toThrow(
        'User is already a member of this community',
      );
    });

    it('should throw NotFoundException when community not found', async () => {
      const user = UserFactory.build();
      const createDto = {
        userId: user.id,
        communityId: 'non-existent-community',
      };

      mockDatabase.community.findUniqueOrThrow.mockRejectedValue(
        new Error('Not found'),
      );

      await expect(service.create(createDto)).rejects.toThrow();
    });

    it('should throw NotFoundException when user not found', async () => {
      const community = CommunityFactory.build();
      const createDto = {
        userId: 'non-existent-user',
        communityId: community.id,
      };

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockRejectedValue(
        new Error('Not found'),
      );

      await expect(service.create(createDto)).rejects.toThrow();
    });

    it('should create membership even if adding to general channel fails', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const createDto = { userId: user.id, communityId: community.id };
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });
      const memberRole = RoleFactory.build({ name: 'Member' });

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.membership.create.mockResolvedValue(membership);
      mockDatabase.channel.findMany.mockResolvedValue([]);
      communityService.addMemberToGeneralChannel.mockRejectedValue(
        new Error('Channel not found'),
      );
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      communityRolesService.assignUserToCommunityRole.mockResolvedValue(
        undefined,
      );

      const loggerWarnSpy = jest
        .spyOn(service['logger'], 'warn')
        .mockImplementation();

      const result = await service.create(createDto);

      expect(result).toBeDefined();
      expect(loggerWarnSpy).toHaveBeenCalledWith(
        expect.stringContaining('Failed to add user'),
        expect.any(Error),
      );

      loggerWarnSpy.mockRestore();
    });

    it('should create Member role if it does not exist', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const createDto = { userId: user.id, communityId: community.id };
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });
      const memberRole = RoleFactory.build({ name: 'Member' });

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.membership.create.mockResolvedValue(membership);
      mockDatabase.channel.findMany.mockResolvedValue([]);
      communityService.addMemberToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce(memberRole);
      communityRolesService.createMemberRoleForCommunity.mockResolvedValue(
        'member-role-id',
      );
      communityRolesService.assignUserToCommunityRole.mockResolvedValue(
        undefined,
      );

      const loggerLogSpy = jest
        .spyOn(service['logger'], 'log')
        .mockImplementation();

      const result = await service.create(createDto);

      expect(result).toBeDefined();
      expect(
        communityRolesService.createMemberRoleForCommunity,
      ).toHaveBeenCalledWith(community.id);
      expect(loggerLogSpy).toHaveBeenCalledWith(
        expect.stringContaining('Member role not found'),
      );

      loggerLogSpy.mockRestore();
    });

    it('should handle error when Member role creation fails', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const createDto = { userId: user.id, communityId: community.id };
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.membership.create.mockResolvedValue(membership);
      mockDatabase.channel.findMany.mockResolvedValue([]);
      communityService.addMemberToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(null);
      communityRolesService.createMemberRoleForCommunity.mockResolvedValue(
        'member-role-id',
      );

      const loggerErrorSpy = jest
        .spyOn(service['logger'], 'error')
        .mockImplementation();

      const result = await service.create(createDto);

      expect(result).toBeDefined();
      expect(loggerErrorSpy).toHaveBeenCalledWith(
        expect.stringContaining('Failed to create or find member role'),
      );

      loggerErrorSpy.mockRestore();
    });

    it.each(['looking up', 'creating'])(
      'should fail the join when %s the Member role fails',
      async (step) => {
        const user = UserFactory.build();
        const community = CommunityFactory.build();
        mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
        mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
        mockDatabase.membership.findUnique.mockResolvedValue(null);
        const failure = new Error('database unavailable');
        communityRolesService.getCommunityMemberRole.mockResolvedValue(null);
        if (step === 'looking up') {
          communityRolesService.getCommunityMemberRole.mockRejectedValue(
            failure,
          );
        } else {
          communityRolesService.createMemberRoleForCommunity.mockRejectedValue(
            failure,
          );
        }

        await expect(
          service.create({ userId: user.id, communityId: community.id }),
        ).rejects.toThrow(failure);
        expect(mockDatabase.membership.create).not.toHaveBeenCalled();
      },
    );

    it('should fail the join when role assignment fails', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const createDto = { userId: user.id, communityId: community.id };
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });
      const memberRole = RoleFactory.build({ name: 'Member' });

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.membership.create.mockResolvedValue(membership);
      mockDatabase.channel.findMany.mockResolvedValue([]);
      communityService.addMemberToGeneralChannel.mockResolvedValue(undefined);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        memberRole,
      );
      communityRolesService.assignUserToCommunityRole.mockRejectedValue(
        new Error('Role assignment failed'),
      );

      const loggerErrorSpy = jest
        .spyOn(service['logger'], 'error')
        .mockImplementation();

      await expect(service.create(createDto)).rejects.toThrow(
        'Role assignment failed',
      );
      // Nothing is announced for a join that rolled back
      expect(eventEmitter.emit).not.toHaveBeenCalled();
      expect(communityService.addMemberToGeneralChannel).not.toHaveBeenCalled();

      loggerErrorSpy.mockRestore();
    });

    it('should refuse when a ban lands before the membership is written', async () => {
      const createDto = { userId: 'user-1', communityId: 'community-1' };
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.communityBan.findUnique
        .mockResolvedValueOnce(null)
        .mockResolvedValueOnce({ active: true, expiresAt: null });
      const loggerErrorSpy = jest
        .spyOn(service['logger'], 'error')
        .mockImplementation();

      await expect(service.create(createDto)).rejects.toThrow(
        'You are banned from this community',
      );
      expect(mockDatabase.membership.create).not.toHaveBeenCalled();

      loggerErrorSpy.mockRestore();
    });

    it('should handle P2002 (duplicate) error', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const createDto = { userId: user.id, communityId: community.id };

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.membership.create.mockRejectedValue({ code: 'P2002' });

      await expect(service.create(createDto)).rejects.toThrow(
        ConflictException,
      );
      await expect(service.create(createDto)).rejects.toThrow(
        'User is already a member of this community',
      );
    });

    it('should handle P2025 (not found) error', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const createDto = { userId: user.id, communityId: community.id };

      mockDatabase.community.findUniqueOrThrow.mockResolvedValue(community);
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue(user);
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.membership.create.mockRejectedValue({ code: 'P2025' });

      await expect(service.create(createDto)).rejects.toThrow(
        NotFoundException,
      );
      await expect(service.create(createDto)).rejects.toThrow(
        'User or community not found',
      );
    });
  });

  // AUTHZ-6: adding someone needs no consent, but a block in either
  // direction refuses it
  describe('create on behalf of another member (blocks)', () => {
    const dto = { userId: 'target-1', communityId: 'community-1' };

    beforeEach(() => {
      mockDatabase.community.findUniqueOrThrow.mockResolvedValue({});
      mockDatabase.user.findUniqueOrThrow.mockResolvedValue({ id: 'target-1' });
      mockDatabase.membership.findUnique.mockResolvedValue(null);
      mockDatabase.communityBan.findUnique.mockResolvedValue(null);
      mockDatabase.membership.create.mockResolvedValue(
        MembershipFactory.build(dto),
      );
      mockDatabase.channel.findMany.mockResolvedValue([]);
      communityRolesService.getCommunityMemberRole.mockResolvedValue(
        RoleFactory.build({ name: 'Member' }),
      );
    });

    it.each([
      ['the target blocked the caller', { blockerId: 'target-1' }],
      ['the caller blocked the target', { blockerId: 'actor-1' }],
    ])('refuses when %s', async (_label, block) => {
      mockDatabase.userBlock.findFirst.mockResolvedValue({
        id: 'b-1',
        ...block,
      });

      await expect(service.create(dto, 'actor-1')).rejects.toThrow(
        ForbiddenException,
      );
      expect(mockDatabase.membership.create).not.toHaveBeenCalled();
      expect(mockDatabase.userBlock.findFirst).toHaveBeenCalledWith({
        where: {
          OR: [
            { blockerId: 'actor-1', blockedId: { in: ['target-1'] } },
            { blockerId: { in: ['target-1'] }, blockedId: 'actor-1' },
          ],
        },
        select: { id: true },
      });
    });

    it('adds them when there is no block', async () => {
      mockDatabase.userBlock.findFirst.mockResolvedValue(null);

      await service.create(dto, 'actor-1');

      expect(mockDatabase.membership.create).toHaveBeenCalled();
    });
  });

  describe('acceptInvite with a custom link', () => {
    const link = {
      communityId: 'c1',
      name: 'our-name',
      uses: 0,
      createdAt: new Date(),
      updatedAt: new Date(),
    };
    const community = { id: 'c1', name: 'name-c1' };

    beforeEach(() => {
      inviteService.validateInviteCode.mockReset();
      inviteService.validateInviteCode.mockResolvedValue(null);
      inviteService.redeemForExistingUser.mockReset();
      customLinkService.findByName.mockReset();
      customLinkService.findByName.mockResolvedValue(link);
      customLinkService.countJoin.mockReset();
      mockDatabase.community.findUnique.mockResolvedValue(community);
      mockDatabase.membership.findUnique.mockResolvedValue(null);
    });

    it('joins its community and counts the join', async () => {
      const create = jest
        .spyOn(service, 'create')
        .mockResolvedValue(
          new MembershipResponseDto(MembershipFactory.build()),
        );

      await expect(service.acceptInvite('Our-Name', 'u1')).resolves.toEqual({
        joined: [community],
        skipped: [],
      });
      expect(create).toHaveBeenCalledWith({ userId: 'u1', communityId: 'c1' });
      expect(customLinkService.countJoin).toHaveBeenCalledWith(
        mockDatabase,
        link,
      );
      expect(inviteService.redeemForExistingUser).not.toHaveBeenCalled();
    });

    it('counts nothing for a member', async () => {
      mockDatabase.membership.findUnique.mockResolvedValue({ id: 'm1' });
      const create = jest.spyOn(service, 'create');

      await expect(service.acceptInvite('our-name', 'u1')).resolves.toEqual({
        joined: [],
        skipped: [{ ...community, reason: 'already_member' }],
      });
      expect(create).not.toHaveBeenCalled();
      expect(customLinkService.countJoin).not.toHaveBeenCalled();
    });

    it('skips a banned account and counts nothing', async () => {
      jest
        .spyOn(service, 'create')
        .mockRejectedValue(
          new ForbiddenException('You are banned from this community'),
        );

      await expect(service.acceptInvite('our-name', 'u1')).resolves.toEqual({
        joined: [],
        skipped: [{ ...community, reason: 'banned' }],
      });
      expect(customLinkService.countJoin).not.toHaveBeenCalled();
    });

    it('refuses a code that is no custom link either', async () => {
      customLinkService.findByName.mockResolvedValue(null);

      await expect(service.acceptInvite('nope', 'u1')).rejects.toThrow(
        'No invite found for the provided code.',
      );
    });

    it('refuses a link whose community is gone', async () => {
      mockDatabase.community.findUnique.mockResolvedValue(null);

      await expect(service.acceptInvite('our-name', 'u1')).rejects.toThrow(
        'No invite found for the provided code.',
      );
    });
  });

  describe('acceptInvite', () => {
    const inviteFor = (
      ...communityIds: string[]
    ): InstanceInviteWithRelations => {
      const invite = InstanceInviteFactory.build({ code: 'INV' });
      // What the invite opens once the use is locked in
      inviteService.lockCommunitiesForUse.mockResolvedValue(communityIds);
      return {
        ...invite,
        defaultCommunities: communityIds.map((communityId) => ({
          id: `${invite.id}-${communityId}`,
          inviteId: invite.id,
          communityId,
        })),
        usages: [],
      };
    };
    const joinedOk = () => new MembershipResponseDto(MembershipFactory.build());

    /** The community rows `acceptInvite` looks up. */
    const communities = (...ids: string[]) =>
      ids.map((id) => ({ id, name: `name-${id}` }));

    beforeEach(() => {
      mockDatabase.$transaction.mockImplementation((cb: any) =>
        cb(mockDatabase),
      );
      mockDatabase.communityBan.findMany.mockResolvedValue([]);
      inviteService.lockCommunitiesForUse.mockReset();
      inviteService.validateInviteCode.mockReset();
      inviteService.redeemForExistingUser.mockReset();
      inviteService.redeemForExistingUser.mockResolvedValue('redeemed');
    });

    it('joins the communities the user is not in yet and counts one use', async () => {
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1', 'c2'));
      mockDatabase.community.findMany.mockResolvedValue(
        communities('c1', 'c2'),
      );
      mockDatabase.membership.findMany.mockResolvedValue([
        { communityId: 'c2' },
      ]);
      const create = jest
        .spyOn(service, 'create')
        .mockResolvedValue(joinedOk());

      const result = await service.acceptInvite('INV', 'u1');

      expect(result.joined).toEqual([{ id: 'c1', name: 'name-c1' }]);
      expect(result.skipped).toEqual([
        { id: 'c2', name: 'name-c2', reason: 'already_member' },
      ]);
      expect(create).toHaveBeenCalledTimes(1);
      expect(create).toHaveBeenCalledWith({
        userId: 'u1',
        communityId: 'c1',
      });
      expect(inviteService.redeemForExistingUser).toHaveBeenCalledTimes(1);
    });

    it('leaves out a community the invite stopped naming before the use', async () => {
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1', 'c2'));
      inviteService.lockCommunitiesForUse.mockResolvedValue(['c2']);
      mockDatabase.community.findMany.mockResolvedValue(
        communities('c1', 'c2'),
      );
      mockDatabase.membership.findMany.mockResolvedValue([]);
      const create = jest
        .spyOn(service, 'create')
        .mockResolvedValue(joinedOk());

      const result = await service.acceptInvite('INV', 'u1');

      expect(result.joined).toEqual([{ id: 'c2', name: 'name-c2' }]);
      expect(create).toHaveBeenCalledTimes(1);
    });

    it('does not spend a use when the user is already in every community', async () => {
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1'));
      mockDatabase.community.findMany.mockResolvedValue(communities('c1'));
      mockDatabase.membership.findMany.mockResolvedValue([
        { communityId: 'c1' },
      ]);
      const create = jest.spyOn(service, 'create');

      const result = await service.acceptInvite('INV', 'u1');

      expect(result.joined).toEqual([]);
      expect(result.skipped).toEqual([
        { id: 'c1', name: 'name-c1', reason: 'already_member' },
      ]);
      expect(create).not.toHaveBeenCalled();
      expect(inviteService.redeemForExistingUser).not.toHaveBeenCalled();
    });

    it('spends no use when nothing is left to join once the use is locked in', async () => {
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1', 'c2'));
      inviteService.lockCommunitiesForUse.mockResolvedValue(['c2']);
      mockDatabase.community.findMany.mockResolvedValue(
        communities('c1', 'c2'),
      );
      mockDatabase.membership.findMany.mockResolvedValue([
        { communityId: 'c2' },
      ]);

      const result = await service.acceptInvite('INV', 'u1');

      expect(result.joined).toEqual([]);
      expect(inviteService.redeemForExistingUser).not.toHaveBeenCalled();
    });

    it('spends no use when the user is banned from everything left to join', async () => {
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1'));
      mockDatabase.community.findMany.mockResolvedValue(communities('c1'));
      mockDatabase.membership.findMany.mockResolvedValue([]);
      mockDatabase.communityBan.findMany.mockResolvedValue([
        { communityId: 'c1' },
      ]);

      const result = await service.acceptInvite('INV', 'u1');

      expect(result.skipped).toEqual([
        { id: 'c1', name: 'name-c1', reason: 'banned' },
      ]);
      expect(inviteService.redeemForExistingUser).not.toHaveBeenCalled();
    });

    it('skips a community that banned the user and still joins the others', async () => {
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1', 'c2'));
      mockDatabase.community.findMany.mockResolvedValue(
        communities('c1', 'c2'),
      );
      mockDatabase.membership.findMany.mockResolvedValue([]);
      const create = jest.spyOn(service, 'create');
      create.mockImplementation(({ communityId }) => {
        if (communityId === 'c2') {
          throw new ForbiddenException('You are banned from this community');
        }
        return Promise.resolve(joinedOk());
      });

      const result = await service.acceptInvite('INV', 'u1');

      expect(result.joined).toEqual([{ id: 'c1', name: 'name-c1' }]);
      expect(result.skipped).toEqual([
        { id: 'c2', name: 'name-c2', reason: 'banned' },
      ]);
      // The community that banned them failed; the request still succeeded.
      expect(inviteService.redeemForExistingUser).toHaveBeenCalledTimes(1);
    });

    it('refuses and joins nothing when the invite expired between validation and redemption', async () => {
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1'));
      mockDatabase.community.findMany.mockResolvedValue(communities('c1'));
      mockDatabase.membership.findMany.mockResolvedValue([]);
      inviteService.redeemForExistingUser.mockResolvedValue('unusable');
      const create = jest.spyOn(service, 'create');

      await expect(service.acceptInvite('INV', 'u1')).rejects.toThrow(
        'No invite found for the provided code.',
      );
      expect(create).not.toHaveBeenCalled();
    });

    it('joins the rest without a second use when the invite is still usable', async () => {
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1', 'c2'));
      mockDatabase.community.findMany.mockResolvedValue(
        communities('c1', 'c2'),
      );
      mockDatabase.membership.findMany.mockResolvedValue([
        { communityId: 'c1' },
      ]);
      inviteService.redeemForExistingUser.mockResolvedValue('already_used');
      jest.spyOn(service, 'create').mockResolvedValue(joinedOk());

      const result = await service.acceptInvite('INV', 'u1');

      expect(result.joined).toEqual([{ id: 'c2', name: 'name-c2' }]);
    });

    it('refuses someone who used the invite before once it no longer validates', async () => {
      // e.g. kicked from a community after joining through an invite that has
      // since been disabled, expired or used up.
      inviteService.validateInviteCode.mockResolvedValue(null);
      const create = jest.spyOn(service, 'create');

      await expect(service.acceptInvite('INV', 'u1')).rejects.toThrow(
        NotFoundException,
      );
      expect(create).not.toHaveBeenCalled();
      expect(inviteService.redeemForExistingUser).not.toHaveBeenCalled();
    });

    it('lets exactly one of several concurrent users use a one-use invite', async () => {
      // A stateful stand-in for the locked redemption: one use, first come.
      let usesLeft = 1;
      const spent = new Set<string>();
      inviteService.redeemForExistingUser.mockImplementation(
        async (_tx, _code, userId) => {
          await Promise.resolve();
          if (spent.has(userId)) return 'already_used';
          if (usesLeft <= 0) return 'unusable';
          usesLeft -= 1;
          spent.add(userId);
          return 'redeemed';
        },
      );
      inviteService.validateInviteCode.mockResolvedValue(inviteFor('c1'));
      mockDatabase.community.findMany.mockResolvedValue(communities('c1'));
      mockDatabase.membership.findMany.mockResolvedValue([]);
      const members = new Set<string>();
      jest.spyOn(service, 'create').mockImplementation(({ userId }) => {
        members.add(userId);
        return Promise.resolve(joinedOk());
      });

      const users = ['u1', 'u2', 'u3', 'u4', 'u5'];
      const results = await Promise.allSettled(
        users.map((id) => service.acceptInvite('INV', id)),
      );

      expect(results.filter((r) => r.status === 'fulfilled')).toHaveLength(1);
      const refused = results.filter((r) => r.status === 'rejected');
      expect(refused).toHaveLength(4);
      for (const r of refused) {
        expect(r.reason).toBeInstanceOf(NotFoundException);
      }
      expect(members.size).toBe(1);
    });

    it('answers 404 exactly like registration for an unusable code', async () => {
      inviteService.validateInviteCode.mockResolvedValue(null);

      await expect(service.acceptInvite('gone', 'u1')).rejects.toThrow(
        'No invite found for the provided code.',
      );
    });
  });

  describe('findAllForCommunity', () => {
    it('should return all memberships for a community with user info and roles', async () => {
      const community = CommunityFactory.build();
      const user1 = UserFactory.build();
      const user2 = UserFactory.build();
      const memberships = [
        {
          ...MembershipFactory.build({
            communityId: community.id,
            userId: user1.id,
          }),
          user: user1,
        },
        {
          ...MembershipFactory.build({
            communityId: community.id,
            userId: user2.id,
          }),
          user: user2,
        },
      ];

      const adminRole = RoleFactory.buildAdmin({
        communityId: community.id,
        position: 10,
      });
      const memberRole = RoleFactory.buildMember({
        communityId: community.id,
        position: 100,
      });

      mockDatabase.membership.findMany.mockResolvedValue(memberships);
      mockDatabase.userRoles.findMany.mockResolvedValue([
        {
          userId: user1.id,
          communityId: community.id,
          roleId: adminRole.id,
          isInstanceRole: false,
          role: adminRole,
        },
        {
          userId: user2.id,
          communityId: community.id,
          roleId: memberRole.id,
          isInstanceRole: false,
          role: memberRole,
        },
      ]);

      const result = await service.findAllForCommunity(community.id);

      expect(result).toBeDefined();
      expect(result.members).toHaveLength(2);
      expect(result.continuationToken).toBeUndefined();

      // User1 should have admin role
      const user1Membership = result.members.find((m) => m.userId === user1.id);
      expect(user1Membership?.roles).toHaveLength(1);
      expect(user1Membership?.roles?.[0].name).toBe('Admin');
      expect(user1Membership?.roles?.[0].position).toBe(10);

      // User2 should have member role
      const user2Membership = result.members.find((m) => m.userId === user2.id);
      expect(user2Membership?.roles).toHaveLength(1);
      expect(user2Membership?.roles?.[0].name).toBe('Member');
      expect(user2Membership?.roles?.[0].position).toBe(100);

      expect(mockDatabase.membership.findMany).toHaveBeenCalledWith({
        where: { communityId: community.id },
        include: {
          user: { select: PUBLIC_USER_SELECT },
        },
        orderBy: [{ joinedAt: 'asc' }, { id: 'asc' }],
        take: 100,
      });

      expect(mockDatabase.userRoles.findMany).toHaveBeenCalledWith({
        where: {
          communityId: community.id,
          userId: { in: [user1.id, user2.id] },
        },
        include: { role: true },
      });
    });

    it('should return empty members array when no memberships exist', async () => {
      const community = CommunityFactory.build();
      mockDatabase.membership.findMany.mockResolvedValue([]);
      mockDatabase.userRoles.findMany.mockResolvedValue([]);

      const result = await service.findAllForCommunity(community.id);

      expect(result).toEqual({ members: [], continuationToken: undefined });
    });

    it('should return memberships without roles when no user roles exist', async () => {
      const community = CommunityFactory.build();
      const user1 = UserFactory.build();
      const memberships = [
        {
          ...MembershipFactory.build({
            communityId: community.id,
            userId: user1.id,
          }),
          user: user1,
        },
      ];

      mockDatabase.membership.findMany.mockResolvedValue(memberships);
      mockDatabase.userRoles.findMany.mockResolvedValue([]);

      const result = await service.findAllForCommunity(community.id);

      expect(result.members).toHaveLength(1);
      expect(result.members[0].roles).toBeUndefined();
    });

    it('should rethrow errors', async () => {
      const community = CommunityFactory.build();
      mockDatabase.membership.findMany.mockRejectedValue(
        new Error('Database error'),
      );

      await expect(service.findAllForCommunity(community.id)).rejects.toThrow(
        'Database error',
      );
    });

    it('should not leak sensitive user fields even when the query returns a full user row', async () => {
      const community = CommunityFactory.build();
      const fullUser = UserFactory.buildComplete({ username: 'alice' });
      const memberships = [
        {
          ...MembershipFactory.build({
            communityId: community.id,
            userId: fullUser.id,
          }),
          user: fullUser,
        },
      ];

      mockDatabase.membership.findMany.mockResolvedValue(memberships);
      mockDatabase.userRoles.findMany.mockResolvedValue([]);

      const result = await service.findAllForCommunity(community.id);

      expect(result.members[0].user).toBeDefined();
      expectNoSensitiveUserFields(result.members[0].user!);
    });

    it('should cap the requested limit passed through to Prisma', async () => {
      const community = CommunityFactory.build();
      mockDatabase.membership.findMany.mockResolvedValue([]);
      mockDatabase.userRoles.findMany.mockResolvedValue([]);

      await service.findAllForCommunity(community.id, 50);

      expect(mockDatabase.membership.findMany).toHaveBeenCalledWith(
        expect.objectContaining({ take: 50 }),
      );
    });

    it('should paginate with a continuationToken (cursor round-trip, no overlap between pages)', async () => {
      const community = CommunityFactory.build();
      // 3 members with page size 2: page1 full (token emitted), page2
      // partial (no token) — exercises both the "more pages" and
      // "reached the end" branches of the nextToken computation.
      const users = Array.from({ length: 3 }, () => UserFactory.build());
      const memberships = users.map((user, index) => ({
        ...MembershipFactory.build({
          communityId: community.id,
          userId: user.id,
          id: `membership-${index}`,
          joinedAt: new Date(1000 + index),
        }),
        user,
      }));

      // Page 1: first 2 memberships, full page -> continuationToken set
      mockDatabase.membership.findMany.mockResolvedValueOnce(
        memberships.slice(0, 2),
      );
      mockDatabase.userRoles.findMany.mockResolvedValue([]);

      const page1 = await service.findAllForCommunity(community.id, 2);

      expect(page1.members).toHaveLength(2);
      expect(page1.continuationToken).toBe('1001_membership-1');
      expect(mockDatabase.membership.findMany).toHaveBeenLastCalledWith({
        where: { communityId: community.id },
        include: { user: { select: PUBLIC_USER_SELECT } },
        orderBy: [{ joinedAt: 'asc' }, { id: 'asc' }],
        take: 2,
      });

      // Page 2: final membership only, partial page -> no continuationToken
      mockDatabase.membership.findMany.mockResolvedValueOnce(
        memberships.slice(2, 3),
      );

      const page2 = await service.findAllForCommunity(
        community.id,
        2,
        page1.continuationToken,
      );

      expect(page2.members).toHaveLength(1);
      expect(page2.continuationToken).toBeUndefined();
      expect(mockDatabase.membership.findMany).toHaveBeenLastCalledWith({
        where: {
          AND: [
            { communityId: community.id },
            {
              joinedAt: { gte: new Date(1001) },
              OR: [
                { joinedAt: { gt: new Date(1001) } },
                { joinedAt: new Date(1001), id: { gt: 'membership-1' } },
              ],
            },
          ],
        },
        include: { user: { select: PUBLIC_USER_SELECT } },
        orderBy: [{ joinedAt: 'asc' }, { id: 'asc' }],
        take: 2,
      });

      // No overlap and no gaps across the two pages
      const page1Ids = page1.members.map((m) => m.userId);
      const page2Ids = page2.members.map((m) => m.userId);
      expect(page1Ids).toEqual(users.slice(0, 2).map((u) => u.id));
      expect(page2Ids).toEqual(users.slice(2, 3).map((u) => u.id));
      expect(page1Ids.filter((id) => page2Ids.includes(id))).toHaveLength(0);
    });

    it.each(['a b', 'x_y', 'abc\u0000', '1_abc\u0000', '123456789012345_a'])(
      'does not query with a malformed token %j',
      async (token) => {
        mockDatabase.membership.findMany.mockResolvedValue([]);
        const page = service.findAllForCommunity('community-1', 2, token);
        await expect(page).rejects.toThrow(BadRequestException);
        expect(mockDatabase.membership.findFirst).not.toHaveBeenCalled();
        expect(mockDatabase.membership.findMany).not.toHaveBeenCalled();
      },
    );
  });

  describe('findViewersForChannel', () => {
    it('refuses a channel that does not exist', async () => {
      channelAccessService.viewersFilter.mockResolvedValue(null);

      await expect(service.findViewersForChannel('gone')).rejects.toThrow(
        NotFoundException,
      );
      expect(mockDatabase.membership.findMany).not.toHaveBeenCalled();
    });

    it('pages only the members the viewer filter matches, without sensitive fields', async () => {
      const where = { communityId: 'community-1', OR: [{ userId: 'in' }] };
      channelAccessService.viewersFilter.mockResolvedValue({
        communityId: 'community-1',
        where,
      });
      const user = UserFactory.buildComplete();
      mockDatabase.membership.findMany.mockResolvedValue([
        {
          ...MembershipFactory.build({
            userId: user.id,
            communityId: 'community-1',
          }),
          user,
        },
      ]);
      mockDatabase.userRoles.findMany.mockResolvedValue([]);

      const page = await service.findViewersForChannel('channel-1', 10);

      expect(mockDatabase.membership.findMany).toHaveBeenCalledWith(
        expect.objectContaining({ where, take: 10 }),
      );
      expect(page.members).toHaveLength(1);
      expectNoSensitiveUserFields(page.members[0].user!);
    });
  });

  describe('findAllForUser', () => {
    it('should return all memberships for a user with community info', async () => {
      const user = UserFactory.build();
      const community1 = CommunityFactory.build();
      const community2 = CommunityFactory.build();
      const memberships = [
        {
          ...MembershipFactory.build({
            userId: user.id,
            communityId: community1.id,
          }),
          community: community1,
        },
        {
          ...MembershipFactory.build({
            userId: user.id,
            communityId: community2.id,
          }),
          community: community2,
        },
      ];

      mockDatabase.membership.findMany.mockResolvedValue(memberships);

      const result = await service.findAllForUser(user.id);

      expect(result).toBeDefined();
      expect(result).toHaveLength(2);
      expect(mockDatabase.membership.findMany).toHaveBeenCalledWith({
        where: { userId: user.id },
        include: {
          community: {
            select: {
              id: true,
              name: true,
              description: true,
              avatar: true,
            },
          },
        },
      });
    });

    it('should return empty array when no memberships exist', async () => {
      const user = UserFactory.build();
      mockDatabase.membership.findMany.mockResolvedValue([]);

      const result = await service.findAllForUser(user.id);

      expect(result).toEqual([]);
    });

    it('should rethrow errors', async () => {
      const user = UserFactory.build();
      mockDatabase.membership.findMany.mockRejectedValue(
        new Error('Database error'),
      );

      await expect(service.findAllForUser(user.id)).rejects.toThrow(
        'Database error',
      );
    });
  });

  describe('findOne', () => {
    it('should return a specific membership', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });

      mockDatabase.membership.findUnique.mockResolvedValue(membership);

      mockDatabase.userRoles.findMany.mockResolvedValue([]);

      const result = await service.findOne(user.id, community.id);

      expect(result).toBeDefined();
      expect(result.roles).toEqual([]);
      expect(mockDatabase.membership.findUnique).toHaveBeenCalledWith({
        where: {
          userId_communityId: {
            userId: user.id,
            communityId: community.id,
          },
        },
      });
    });

    it("includes the member's roles in that community, for their profile", async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });
      const createdAt = new Date('2026-01-01T00:00:00Z');
      mockDatabase.membership.findUnique.mockResolvedValue(membership);
      mockDatabase.userRoles.findMany.mockResolvedValue([
        {
          userId: user.id,
          role: {
            id: 'r-admin',
            name: 'Admin',
            actions: [],
            createdAt,
            isDefault: false,
            position: 1,
          },
        },
        {
          userId: user.id,
          role: {
            id: 'r-member',
            name: 'Member',
            actions: [],
            createdAt,
            isDefault: true,
            position: 100,
          },
        },
      ]);

      const result = await service.findOne(user.id, community.id);

      expect(mockDatabase.userRoles.findMany).toHaveBeenCalledWith({
        where: { communityId: community.id, userId: { in: [user.id] } },
        include: { role: true },
      });
      expect(result.roles?.map((role) => role.name)).toEqual([
        'Admin',
        'Member',
      ]);
      expect(result.roles?.[0]).toEqual({
        id: 'r-admin',
        name: 'Admin',
        actions: [],
        createdAt,
        isDefault: false,
        position: 1,
      });
    });

    it('should throw NotFoundException when membership not found', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();

      mockDatabase.membership.findUnique.mockResolvedValue(null);

      await expect(service.findOne(user.id, community.id)).rejects.toThrow(
        NotFoundException,
      );
      await expect(service.findOne(user.id, community.id)).rejects.toThrow(
        'Membership not found',
      );
    });
  });

  describe('remove', () => {
    it('should remove membership and all related data in transaction', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });

      mockDatabase.membership.findUniqueOrThrow.mockResolvedValue(membership);

      const mockTx = {
        threadSubscriber: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        $queryRaw: jest.fn().mockResolvedValue([]),
        channelMembership: {
          deleteMany: jest.fn().mockResolvedValue({ count: 5 }),
        },
        aliasGroupMember: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        readReceipt: {
          deleteMany: jest.fn().mockResolvedValue({ count: 3 }),
        },
        notification: {
          deleteMany: jest.fn().mockResolvedValue({ count: 2 }),
        },
        channelNotificationOverride: {
          deleteMany: jest.fn().mockResolvedValue({ count: 1 }),
        },
        userRoles: {
          deleteMany: jest.fn().mockResolvedValue({ count: 2 }),
        },
        membership: {
          delete: jest.fn().mockResolvedValue(membership),
        },
      };

      // eslint-disable-next-line @typescript-eslint/require-await
      mockDatabase.$transaction.mockImplementation(async (callback) => {
        return callback(mockTx);
      });

      await service.remove(user.id, community.id);

      expect(mockTx.channelMembership.deleteMany).toHaveBeenCalledWith({
        where: {
          userId: user.id,
          channel: {
            communityId: community.id,
          },
        },
      });
      expect(mockTx.userRoles.deleteMany).toHaveBeenCalledWith({
        where: {
          userId: user.id,
          communityId: community.id,
        },
      });
      // Leaving drops the thread subscriptions in the community too
      expect(mockTx.threadSubscriber.deleteMany).toHaveBeenCalledWith({
        where: {
          userId: user.id,
          parentMessage: { channel: { communityId: community.id } },
        },
      });
      // Read receipts are kept; notification settings and notifications go
      expect(mockTx.readReceipt.deleteMany).not.toHaveBeenCalled();
      expect(mockTx.notification.deleteMany).toHaveBeenCalledWith({
        where: {
          userId: user.id,
          channel: { communityId: community.id },
        },
      });
      expect(
        mockTx.channelNotificationOverride.deleteMany,
      ).toHaveBeenCalledWith({
        where: {
          userId: user.id,
          channel: { communityId: community.id },
        },
      });
      expect(mockTx.membership.delete).toHaveBeenCalledWith({
        where: {
          userId_communityId: {
            userId: user.id,
            communityId: community.id,
          },
        },
      });
      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
        RoomEvents.MODERATION_USER_KICKED,
        { userId: user.id, communityId: community.id },
      );
      // Role assignments were removed via the raw tx.userRoles.deleteMany
      // above, which bypasses CommunityRolesService — remove() must bump explicitly.
      expect(permissionsCacheService.bumpUserEpoch).toHaveBeenCalledWith(
        user.id,
      );
    });

    // AUTHZ-4: the last holder of the top role can't leave
    describe('last top-role holder', () => {
      const removalTx = () => ({
        $queryRaw: jest.fn().mockResolvedValue([]),
        threadSubscriber: { deleteMany: jest.fn() },
        channelMembership: { deleteMany: jest.fn() },
        aliasGroupMember: { deleteMany: jest.fn() },
        readReceipt: { deleteMany: jest.fn() },
        notification: { deleteMany: jest.fn() },
        channelNotificationOverride: { deleteMany: jest.fn() },
        userRoles: { deleteMany: jest.fn() },
        membership: { delete: jest.fn() },
      });

      it('refuses leaving, inside the removal transaction', async () => {
        const tx = removalTx();
        mockDatabase.membership.findUniqueOrThrow.mockResolvedValue({});
        mockDatabase.$transaction.mockImplementation((cb) => cb(tx));
        communityRolesService.assertKeepsTopHolder.mockRejectedValue(
          new ForbiddenException('last'),
        );

        await expect(service.remove('admin-1', 'community-1')).rejects.toThrow(
          ForbiddenException,
        );
        expect(communityRolesService.assertKeepsTopHolder).toHaveBeenCalledWith(
          tx,
          'admin-1',
          'community-1',
          undefined,
          "The owner can't leave the community. Transfer ownership first, or delete the community.",
        );
        expect(tx.membership.delete).not.toHaveBeenCalled();
        expect(tx.userRoles.deleteMany).not.toHaveBeenCalled();
      });

      it('applies to removing yourself through DELETE_MEMBER', async () => {
        mockDatabase.membership.findUniqueOrThrow.mockResolvedValue({});
        mockDatabase.$transaction.mockImplementation((cb) => cb(removalTx()));
        communityRolesService.assertKeepsTopHolder.mockRejectedValue(
          new ForbiddenException('last'),
        );

        await expect(
          service.removeByActor(
            { id: 'admin-1', role: 'USER' },
            'admin-1',
            'community-1',
          ),
        ).rejects.toThrow(ForbiddenException);
      });

      it('does not apply to the instance owner removing someone else', async () => {
        const tx = removalTx();
        mockDatabase.membership.findUniqueOrThrow.mockResolvedValue({});
        mockDatabase.$transaction.mockImplementation((cb) => cb(tx));
        mockDatabase.moderationLog.create.mockResolvedValue({});
        communityRolesService.assertKeepsTopHolder.mockRejectedValue(
          new ForbiddenException('last'),
        );

        await service.removeByActor(
          { id: 'owner-1', role: 'OWNER' },
          'admin-1',
          'community-1',
        );

        expect(
          communityRolesService.assertKeepsTopHolder,
        ).not.toHaveBeenCalled();
        expect(tx.membership.delete).toHaveBeenCalled();
      });

      it('announces self-removal like a leave, with no moderation log', async () => {
        mockDatabase.membership.findUniqueOrThrow.mockResolvedValue({});
        mockDatabase.$transaction.mockImplementation((cb) => cb(removalTx()));

        await service.removeByActor(
          { id: 'member-1', role: 'USER' },
          'member-1',
          'community-1',
        );

        expect(websocketServiceMock.sendToRoom).toHaveBeenCalledWith(
          'user:member-1',
          ServerEvents.MEMBER_LEFT_COMMUNITY,
          { communityId: 'community-1', userId: 'member-1' },
        );
        expect(websocketServiceMock.sendToRoom).not.toHaveBeenCalledWith(
          'user:member-1',
          ServerEvents.USER_KICKED,
          expect.anything(),
        );
        expect(mockDatabase.moderationLog.create).not.toHaveBeenCalled();
      });

      // RT-4: who removed them goes to the target only
      it('tells the community who was removed, not by whom', async () => {
        mockDatabase.membership.findUniqueOrThrow.mockResolvedValue({});
        mockDatabase.$transaction.mockImplementation((cb) => cb(removalTx()));
        mockDatabase.moderationLog.create.mockResolvedValue({});
        const websocketService = websocketServiceMock;

        await service.removeByActor(
          { id: 'owner-1', role: 'OWNER' },
          'member-1',
          'community-1',
        );

        expect(websocketService.sendToRoom).toHaveBeenCalledWith(
          'community:community-1',
          ServerEvents.USER_KICKED,
          { communityId: 'community-1', userId: 'member-1' },
        );
        expect(websocketService.sendToRoom).toHaveBeenCalledWith(
          'user:member-1',
          ServerEvents.USER_KICKED,
          {
            communityId: 'community-1',
            userId: 'member-1',
            moderatorId: 'owner-1',
          },
        );
      });
    });

    it('should throw NotFoundException when membership not found', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();

      mockDatabase.membership.findUniqueOrThrow.mockRejectedValue(
        new Error('Not found'),
      );

      await expect(service.remove(user.id, community.id)).rejects.toThrow();
    });

    it('should handle P2025 error from transaction', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });

      mockDatabase.membership.findUniqueOrThrow.mockResolvedValue(membership);
      mockDatabase.$transaction.mockRejectedValue({ code: 'P2025' });

      await expect(service.remove(user.id, community.id)).rejects.toThrow(
        NotFoundException,
      );
      await expect(service.remove(user.id, community.id)).rejects.toThrow(
        'Membership not found',
      );
    });

    it('should log successful removal', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });

      mockDatabase.membership.findUniqueOrThrow.mockResolvedValue(membership);

      const mockTx = {
        $queryRaw: jest.fn().mockResolvedValue([]),
        threadSubscriber: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        channelMembership: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        aliasGroupMember: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        readReceipt: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        notification: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        channelNotificationOverride: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        userRoles: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        membership: {
          delete: jest.fn().mockResolvedValue(membership),
        },
      };

      // eslint-disable-next-line @typescript-eslint/require-await
      mockDatabase.$transaction.mockImplementation(async (callback) => {
        return callback(mockTx);
      });

      const loggerLogSpy = jest
        .spyOn(service['logger'], 'log')
        .mockImplementation();

      await service.remove(user.id, community.id);

      expect(loggerLogSpy).toHaveBeenCalledWith(
        expect.stringContaining(`Removed user ${user.id}`),
      );

      loggerLogSpy.mockRestore();
    });
  });

  describe('leave', () => {
    const leaveTx = () => ({
      $queryRaw: jest.fn().mockResolvedValue([]),
      threadSubscriber: {
        deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
      },
      channelMembership: {
        deleteMany: jest.fn().mockResolvedValue({ count: 2 }),
      },
      aliasGroupMember: {
        deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
      },
      readReceipt: { deleteMany: jest.fn().mockResolvedValue({ count: 1 }) },
      notification: { deleteMany: jest.fn().mockResolvedValue({ count: 1 }) },
      channelNotificationOverride: {
        deleteMany: jest.fn().mockResolvedValue({ count: 1 }),
      },
      userRoles: { deleteMany: jest.fn().mockResolvedValue({ count: 2 }) },
      membership: { delete: jest.fn().mockResolvedValue({}) },
    });

    it('removes the membership and tells the leaver and the community, as a kick does', async () => {
      const tx = leaveTx();
      mockDatabase.membership.findUniqueOrThrow.mockResolvedValue(
        MembershipFactory.build({ userId: 'member-1', communityId: 'c-1' }),
      );
      mockDatabase.$transaction.mockImplementation((cb) => cb(tx));

      await service.leave('member-1', 'c-1');

      expect(tx.channelMembership.deleteMany).toHaveBeenCalledWith({
        where: { userId: 'member-1', channel: { communityId: 'c-1' } },
      });
      expect(tx.readReceipt.deleteMany).not.toHaveBeenCalled();
      expect(tx.notification.deleteMany).toHaveBeenCalledWith({
        where: { userId: 'member-1', channel: { communityId: 'c-1' } },
      });
      expect(tx.channelNotificationOverride.deleteMany).toHaveBeenCalledWith({
        where: { userId: 'member-1', channel: { communityId: 'c-1' } },
      });
      expect(tx.userRoles.deleteMany).toHaveBeenCalledWith({
        where: { userId: 'member-1', communityId: 'c-1' },
      });
      expect(tx.membership.delete).toHaveBeenCalled();
      // Same domain event as a kick: sockets leave the rooms, voice ends
      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
        RoomEvents.MODERATION_USER_KICKED,
        { userId: 'member-1', communityId: 'c-1' },
      );
      // The leaver's own sessions drop the community (not as a kick); everyone
      // else's member list gets refetched
      expect(websocketServiceMock.sendToRoom).toHaveBeenCalledWith(
        RoomName.user('member-1'),
        ServerEvents.MEMBER_LEFT_COMMUNITY,
        { communityId: 'c-1', userId: 'member-1' },
      );
      expect(websocketServiceMock.sendToRoom).toHaveBeenCalledWith(
        RoomName.community('c-1'),
        ServerEvents.USER_KICKED,
        { communityId: 'c-1', userId: 'member-1' },
      );
    });

    it('refuses the owner with a clear message and changes nothing', async () => {
      const tx = leaveTx();
      mockDatabase.membership.findUniqueOrThrow.mockResolvedValue({});
      mockDatabase.$transaction.mockImplementation((cb) => cb(tx));
      communityRolesService.assertKeepsTopHolder.mockRejectedValue(
        new ForbiddenException(
          "The owner can't leave the community. Transfer ownership first, or delete the community.",
        ),
      );

      await expect(service.leave('owner-1', 'c-1')).rejects.toThrow(
        "The owner can't leave the community. Transfer ownership first, or delete the community.",
      );

      expect(tx.membership.delete).not.toHaveBeenCalled();
      expect(websocketServiceMock.sendToRoom).not.toHaveBeenCalled();
    });

    it('throws NotFoundException for a non-member', async () => {
      mockDatabase.membership.findUniqueOrThrow.mockRejectedValue({
        code: 'P2025',
      });

      await expect(service.leave('stranger-1', 'c-1')).rejects.toThrow(
        NotFoundException,
      );
      await expect(service.leave('stranger-1', 'c-1')).rejects.toThrow(
        'Membership not found',
      );

      expect(mockDatabase.$transaction).not.toHaveBeenCalled();
      expect(websocketServiceMock.sendToRoom).not.toHaveBeenCalled();
    });
  });

  describe('isMember', () => {
    it('should return true when user is a member', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();
      const membership = MembershipFactory.build({
        userId: user.id,
        communityId: community.id,
      });

      mockDatabase.membership.findUnique.mockResolvedValue(membership);

      const result = await service.isMember(user.id, community.id);

      expect(result).toBe(true);
    });

    it('should return false when user is not a member', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();

      mockDatabase.membership.findUnique.mockResolvedValue(null);

      const result = await service.isMember(user.id, community.id);

      expect(result).toBe(false);
    });

    it('should propagate database errors', async () => {
      const user = UserFactory.build();
      const community = CommunityFactory.build();

      mockDatabase.membership.findUnique.mockRejectedValue(
        new Error('Database error'),
      );

      await expect(service.isMember(user.id, community.id)).rejects.toThrow(
        'Database error',
      );
    });
  });

  describe('searchMembers', () => {
    it('should search members by username with default limit', async () => {
      const community = CommunityFactory.build();
      const user1 = UserFactory.build({ username: 'alice' });
      const user2 = UserFactory.build({ username: 'alex' });
      const memberships = [
        {
          ...MembershipFactory.build({
            communityId: community.id,
            userId: user1.id,
          }),
          user: user1,
        },
        {
          ...MembershipFactory.build({
            communityId: community.id,
            userId: user2.id,
          }),
          user: user2,
        },
      ];

      mockDatabase.membership.findMany.mockResolvedValue(memberships);

      const result = await service.searchMembers(community.id, 'al');

      expect(result).toBeDefined();
      expect(result).toHaveLength(2);
      expect(mockDatabase.membership.findMany).toHaveBeenCalledWith({
        where: {
          communityId: community.id,
          user: {
            OR: [
              {
                username: {
                  contains: 'al',
                  mode: 'insensitive',
                },
              },
              {
                displayName: {
                  contains: 'al',
                  mode: 'insensitive',
                },
              },
            ],
          },
        },
        include: {
          user: { select: PUBLIC_USER_SELECT },
        },
        take: 10,
        orderBy: {
          user: {
            username: 'asc',
          },
        },
      });
    });

    it('should not leak sensitive user fields even when the query returns a full user row', async () => {
      const community = CommunityFactory.build();
      const fullUser = UserFactory.buildComplete({ username: 'alice' });
      const memberships = [
        {
          ...MembershipFactory.build({
            communityId: community.id,
            userId: fullUser.id,
          }),
          user: fullUser,
        },
      ];

      mockDatabase.membership.findMany.mockResolvedValue(memberships);

      const result = await service.searchMembers(community.id, 'al');

      expect(result[0].user).toBeDefined();
      expectNoSensitiveUserFields(result[0].user!);
    });

    it('should search members by displayName', async () => {
      const community = CommunityFactory.build();
      const user1 = UserFactory.build({ displayName: 'John Doe' });
      const memberships = [
        {
          ...MembershipFactory.build({
            communityId: community.id,
            userId: user1.id,
          }),
          user: user1,
        },
      ];

      mockDatabase.membership.findMany.mockResolvedValue(memberships);

      const result = await service.searchMembers(community.id, 'john');

      expect(result).toBeDefined();
      expect(result).toHaveLength(1);
    });

    it('should use custom limit parameter', async () => {
      const community = CommunityFactory.build();
      mockDatabase.membership.findMany.mockResolvedValue([]);

      await service.searchMembers(community.id, 'test', 5);

      expect(mockDatabase.membership.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          take: 5,
        }),
      );
    });

    it('should return empty array when no members match', async () => {
      const community = CommunityFactory.build();
      mockDatabase.membership.findMany.mockResolvedValue([]);

      const result = await service.searchMembers(community.id, 'nomatch');

      expect(result).toEqual([]);
    });

    it('should order results by username ascending', async () => {
      const community = CommunityFactory.build();
      mockDatabase.membership.findMany.mockResolvedValue([]);

      await service.searchMembers(community.id, 'test');

      expect(mockDatabase.membership.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          orderBy: {
            user: {
              username: 'asc',
            },
          },
        }),
      );
    });

    it('should rethrow errors', async () => {
      const community = CommunityFactory.build();
      mockDatabase.membership.findMany.mockRejectedValue(
        new Error('Database error'),
      );

      await expect(service.searchMembers(community.id, 'test')).rejects.toThrow(
        'Database error',
      );
    });
  });

  describe('findOnline', () => {
    it('reads only the online memberships, in bounded id lists', async () => {
      const onlineUserIds = Array.from({ length: 25_000 }, (_, i) => `u${i}`);
      presenceService.getCommunityPresence.mockResolvedValue({
        onlineUserIds,
        idleUserIds: [],
        onlineCount: onlineUserIds.length,
        memberCount: 90_000,
      });
      mockDatabase.membership.findMany.mockResolvedValue([]);
      mockDatabase.userRoles.findMany.mockResolvedValue([]);
      mockDatabase.user.findMany.mockResolvedValue([]);

      await service.findOnline('community-1');

      const asked = mockDatabase.membership.findMany.mock.calls.map(
        ([args]) =>
          (args as { where: { userId?: { in: string[] } } }).where.userId?.in ??
          [],
      );
      expect(asked.map((ids) => ids.length)).toEqual([10_000, 10_000, 5_000]);
      expect(asked.flat()).toEqual(onlineUserIds);
    });
  });
});
