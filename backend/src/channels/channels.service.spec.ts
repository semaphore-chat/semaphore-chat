import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ChannelsService } from './channels.service';
import { DatabaseService } from '@/database/database.service';
import {
  ConflictException,
  ForbiddenException,
  NotFoundException,
} from '@nestjs/common';
import { ChannelType, InstanceRole, RbacActions } from '@prisma/client';
import { createMockDatabase, UserFactory, ChannelFactory } from '@/test-utils';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { PermissionsService } from '@/roles/permissions.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';

describe('ChannelsService', () => {
  let service: ChannelsService;
  let mockDatabase: any;
  let eventEmitter: Mocked<EventEmitter2>;
  let channelAccessService: Mocked<ChannelAccessService>;
  let websocketService: Mocked<WebsocketService>;
  let permissionsService: Mocked<PermissionsService>;

  beforeEach(async () => {
    mockDatabase = createMockDatabase();

    const { unit, unitRef } = await TestBed.solitary(ChannelsService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .compile();

    service = unit;
    eventEmitter = unitRef.get(EventEmitter2);
    channelAccessService = unitRef.get(ChannelAccessService);
    websocketService = unitRef.get(WebsocketService);
    permissionsService = unitRef.get(PermissionsService);
    channelAccessService.stillAllows.mockResolvedValue(true);
    channelAccessService.audienceRoomFor.mockImplementation((id) =>
      Promise.resolve(`community:of-${id}`),
    );
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('create', () => {
    // The creator is a member of the community: every lock finds its row
    beforeEach(() => {
      mockDatabase.$queryRaw.mockResolvedValue([{ id: 'locked' }]);
    });

    const dto = (isPrivate: boolean) => ({
      name: 'secret',
      communityId: 'community-123',
      type: ChannelType.TEXT,
      isPrivate,
    });
    const arrange = (isPrivate: boolean) => {
      const channel = ChannelFactory.build({ isPrivate, position: 0 });
      mockDatabase.channel.aggregate.mockResolvedValue({
        _max: { position: null },
      });
      mockDatabase.channel.create.mockResolvedValue(channel);
      mockDatabase.channelMembership.create.mockResolvedValue({});
      return channel;
    };

    it("writes the creator's row after locking the user and the membership", async () => {
      const user = UserFactory.build();
      arrange(true);
      const order: string[] = [];
      mockDatabase.$queryRaw.mockImplementation((s: TemplateStringsArray) => {
        order.push(
          s.join('?').includes('"User"') ? 'lock-user' : 'lock-membership',
        );
        return Promise.resolve([{ id: 'locked' }]);
      });
      mockDatabase.channelMembership.create.mockImplementation(() => {
        order.push('row');
        return Promise.resolve({});
      });

      await service.create(dto(true), user);

      expect(order).toEqual(['lock-user', 'lock-membership', 'row']);
    });

    it('refuses with 403 and writes no row when the creator is no longer a member', async () => {
      const user = UserFactory.build({ role: InstanceRole.USER });
      arrange(true);
      mockDatabase.$queryRaw.mockResolvedValue([]);

      await expect(service.create(dto(true), user)).rejects.toThrow(
        ForbiddenException,
      );
      expect(mockDatabase.channelMembership.create).not.toHaveBeenCalled();
      // The throw is inside the transaction, so the channel is rolled back too
      expect(eventEmitter.emit).not.toHaveBeenCalled();
    });

    it('lets an instance owner outside the community create the channel, without a row', async () => {
      const user = UserFactory.build({ role: InstanceRole.OWNER });
      const channel = arrange(true);
      mockDatabase.$queryRaw.mockResolvedValue([]);

      const result = await service.create(dto(true), user);

      expect(result).toEqual(channel);
      expect(mockDatabase.channelMembership.create).not.toHaveBeenCalled();
    });

    it('should create a channel and add creator as member', async () => {
      const user = UserFactory.build();
      const createDto = {
        name: 'announcements',
        communityId: 'community-123',
        type: ChannelType.TEXT,
        isPrivate: false,
      } as any;
      const channel = ChannelFactory.build({ position: 0 });

      mockDatabase.channel.aggregate.mockResolvedValue({
        _max: { position: null },
      });
      mockDatabase.channel.create.mockResolvedValue(channel);
      mockDatabase.channelMembership.create.mockResolvedValue({
        userId: user.id,
        channelId: channel.id,
      });

      const result = await service.create(createDto, user);

      expect(result).toEqual(channel);
      expect(mockDatabase.channel.create).toHaveBeenCalledWith({
        data: { ...createDto, position: 0 },
      });
      expect(mockDatabase.channelMembership.create).toHaveBeenCalledWith({
        data: {
          userId: user.id,
          channelId: channel.id,
        },
      });
      expect(eventEmitter.emit).toHaveBeenCalledWith(
        RoomEvents.CHANNEL_CREATED,
        {
          channelId: channel.id,
          communityId: channel.communityId,
        },
      );
    });

    it('announces a channel only the creator can see to the creator alone', async () => {
      const user = UserFactory.build();
      const channel = ChannelFactory.build({ isPrivate: true, position: 0 });
      mockDatabase.channel.aggregate.mockResolvedValue({
        _max: { position: null },
      });
      mockDatabase.channel.create.mockResolvedValue(channel);
      mockDatabase.channelMembership.create.mockResolvedValue({});
      channelAccessService.audienceRoomFor.mockResolvedValue(channel.id);

      await service.create(
        {
          name: 'secret',
          communityId: channel.communityId,
          type: ChannelType.TEXT,
          isPrivate: true,
        },
        user,
      );

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        `user:${user.id}`,
        ServerEvents.CHANNEL_CREATED,
        expect.anything(),
      );
    });

    it('should throw ConflictException for duplicate channel name', async () => {
      const user = UserFactory.build();
      const createDto = {
        name: 'general',
        communityId: 'community-123',
        type: ChannelType.TEXT,
        isPrivate: false,
      } as any;

      mockDatabase.channel.aggregate.mockResolvedValue({
        _max: { position: null },
      });
      const duplicateError = { code: 'P2002' };
      mockDatabase.channel.create.mockRejectedValue(duplicateError);

      await expect(service.create(createDto, user)).rejects.toThrow(
        ConflictException,
      );
      await expect(service.create(createDto, user)).rejects.toThrow(
        'Channel with this name already exists in the community',
      );
    });

    it('should rethrow non-P2002 errors', async () => {
      const user = UserFactory.build();
      const createDto = {
        name: 'test-channel',
        communityId: 'community-123',
        type: ChannelType.TEXT,
        isPrivate: false,
      } as any;

      mockDatabase.channel.aggregate.mockResolvedValue({
        _max: { position: null },
      });
      mockDatabase.channel.create.mockRejectedValue(
        new Error('DB connection error'),
      );

      await expect(service.create(createDto, user)).rejects.toThrow(
        'DB connection error',
      );
    });

    it('should create private channels', async () => {
      const user = UserFactory.build();
      const createDto = {
        name: 'private-discussion',
        communityId: 'community-123',
        type: ChannelType.TEXT,
        isPrivate: true,
      } as any;
      const channel = ChannelFactory.build({ isPrivate: true, position: 0 });

      mockDatabase.channel.aggregate.mockResolvedValue({
        _max: { position: null },
      });
      mockDatabase.channel.create.mockResolvedValue(channel);
      mockDatabase.channelMembership.create.mockResolvedValue({
        userId: user.id,
        channelId: channel.id,
      });

      const result = await service.create(createDto, user);

      expect(result.isPrivate).toBe(true);
    });

    it('should create voice channels', async () => {
      const user = UserFactory.build();
      const createDto = {
        name: 'voice-chat',
        communityId: 'community-123',
        type: ChannelType.VOICE,
        isPrivate: false,
      } as any;
      const channel = ChannelFactory.build({
        type: ChannelType.VOICE,
        position: 0,
      });

      mockDatabase.channel.aggregate.mockResolvedValue({
        _max: { position: null },
      });
      mockDatabase.channel.create.mockResolvedValue(channel);
      mockDatabase.channelMembership.create.mockResolvedValue({
        userId: user.id,
        channelId: channel.id,
      });

      const result = await service.create(createDto, user);

      expect(result.type).toBe(ChannelType.VOICE);
    });
  });

  describe('findAll', () => {
    it('returns only the channels the user can see', async () => {
      const communityId = 'community-123';
      const visible = ChannelFactory.build({ communityId });
      const hidden = ChannelFactory.build({ communityId, isPrivate: true });

      mockDatabase.channel.findMany.mockResolvedValue([visible, hidden]);
      channelAccessService.visibleChannelIds.mockResolvedValue([visible.id]);

      const result = await service.findAll(communityId, 'user-1');

      expect(result).toEqual([visible]);
      expect(channelAccessService.visibleChannelIds).toHaveBeenCalledWith(
        'user-1',
        communityId,
      );
      expect(mockDatabase.channel.findMany).toHaveBeenCalledWith({
        where: { communityId },
        orderBy: [{ type: 'asc' }, { position: 'asc' }, { createdAt: 'asc' }],
        take: 500,
      });
    });

    it('should return empty array when no channels exist', async () => {
      const communityId = 'community-123';
      mockDatabase.channel.findMany.mockResolvedValue([]);
      channelAccessService.visibleChannelIds.mockResolvedValue([]);

      const result = await service.findAll(communityId, 'user-1');

      expect(result).toEqual([]);
    });
  });

  describe('findOne', () => {
    it('should return a channel by ID', async () => {
      const channel = ChannelFactory.build();
      mockDatabase.channel.findUnique.mockResolvedValue(channel);

      const result = await service.findOne(channel.id);

      expect(result).toEqual(channel);
      expect(mockDatabase.channel.findUnique).toHaveBeenCalledWith({
        where: { id: channel.id },
      });
    });

    it('should throw NotFoundException when channel not found', async () => {
      mockDatabase.channel.findUnique.mockResolvedValue(null);

      await expect(service.findOne('nonexistent')).rejects.toThrow(
        NotFoundException,
      );
      await expect(service.findOne('nonexistent')).rejects.toThrow(
        'Channel not found',
      );
    });
  });

  describe('update', () => {
    const manager = { id: 'manager-1', role: InstanceRole.USER };
    const owner = { id: 'owner-1', role: InstanceRole.OWNER };

    // $queryRaw answers the row locks: the channel's visibility as locked
    // (null = gone), and whether the actor's community membership exists
    const mockLocks = (channel: boolean | null, membership = true) =>
      mockDatabase.$queryRaw.mockImplementation(
        (strings: TemplateStringsArray) =>
          Promise.resolve(
            strings.join('?').includes('"Channel"')
              ? channel === null
                ? []
                : [{ isPrivate: channel }]
              : membership
                ? [{ id: 'membership-1' }]
                : [],
          ),
      );
    const lockSql = () =>
      mockDatabase.$queryRaw.mock.calls.map((c: any) => c[0].join('?'));

    beforeEach(() => {
      mockLocks(false); // public, and the actor is a member
      permissionsService.getCommunityActions.mockResolvedValue([
        RbacActions.UPDATE_CHANNEL,
        RbacActions.MANAGE_CHANNEL_PERMISSIONS,
      ]);
      // A Moderator-ranked manager; nobody else ranked at or above them
      permissionsService.getRank.mockResolvedValue({ best: 20, isTop: false });
      permissionsService.usersRankedAtOrAbove.mockResolvedValue(new Map());
      channelAccessService.channelMemberIds.mockResolvedValue([]);
      // Public: everyone sees it. Private: the member list does.
      channelAccessService.viewersAmong.mockImplementation(
        async (channelId, ids, change) =>
          new Set(
            change?.private
              ? await channelAccessService.channelMemberIds(channelId, ids)
              : ids,
          ),
      );
      permissionsService.instanceOwnerIds.mockResolvedValue(new Set());
    });

    describe('public -> private (an @everyone view deny)', () => {
      const channelId = 'channel-123';
      const higher = new Map([
        ['admin-user', [{ id: 'admin-role', actions: [] }]],
        ['peer-mod', [{ id: 'mod-role', actions: [] }]],
      ]);

      beforeEach(() => {
        mockDatabase.channel.findUnique.mockResolvedValue({
          isPrivate: false,
          communityId: 'community-1',
        });
        mockDatabase.channel.update.mockResolvedValue(
          ChannelFactory.build({ id: channelId, isPrivate: true }),
        );
        permissionsService.usersRankedAtOrAbove.mockResolvedValue(higher);
      });

      it('is refused when someone ranked at or above the actor is not on the member list (review probe)', async () => {
        channelAccessService.channelMemberIds.mockResolvedValue(['peer-mod']);

        await expect(
          service.update(channelId, { isPrivate: true }, manager),
        ).rejects.toThrow(
          'Making this channel private would hide it from members ranked at or above you. Ask an admin to do it.',
        );
        expect(mockDatabase.channel.update).not.toHaveBeenCalled();
        expect(permissionsService.usersRankedAtOrAbove).toHaveBeenCalledWith(
          'community-1',
          20,
          manager.id,
          undefined,
        );
        expect(channelAccessService.channelMemberIds).toHaveBeenCalledWith(
          channelId,
          ['admin-user', 'peer-mod'],
        );
      });

      it('is allowed when every higher-ranked and peer user is a channel member', async () => {
        channelAccessService.channelMemberIds.mockResolvedValue([
          'admin-user',
          'peer-mod',
        ]);

        await service.update(channelId, { isPrivate: true }, manager);

        expect(mockDatabase.channel.update).toHaveBeenCalled();
      });

      it('keeps the person who made it private on the member list', async () => {
        channelAccessService.channelMemberIds.mockResolvedValue([
          'admin-user',
          'peer-mod',
        ]);
        let inTransaction = false;
        let upsertInTransaction = false;
        mockDatabase.$transaction.mockImplementation(async (cb) => {
          inTransaction = true;
          const result = await cb(mockDatabase);
          inTransaction = false;
          return result;
        });
        mockDatabase.channelMembership.upsert.mockImplementation(() => {
          upsertInTransaction = inTransaction;
          return Promise.resolve({});
        });
        eventEmitter.emitAsync.mockImplementation(() => {
          expect(inTransaction).toBe(false);
          return Promise.resolve([]);
        });

        await service.update(channelId, { isPrivate: true }, manager);

        expect(upsertInTransaction).toBe(true);
        // Channel locked for the change first, then the membership (shared):
        // once for the rights recheck, once for the member-list row
        const sql = lockSql();
        expect(sql).toHaveLength(5);
        expect(sql[0]).toContain('"Channel"');
        expect(sql[0]).toContain('FOR UPDATE');
        expect(sql[1]).toContain('"User"');
        expect(sql[1]).toContain('FOR KEY SHARE');
        expect(sql[2]).toContain('"Membership"');
        expect(sql[2]).toContain('FOR SHARE');
        expect(mockDatabase.channelMembership.upsert).toHaveBeenCalledWith({
          where: {
            userId_channelId: { userId: manager.id, channelId },
          },
          create: { userId: manager.id, channelId, addedBy: manager.id },
          update: {},
        });
      });

      it('drops the member-list rows of those who cannot see it, before the flip', async () => {
        await service.update(channelId, { isPrivate: true }, owner);

        expect(channelAccessService.dropHiddenListRows).toHaveBeenCalledWith(
          mockDatabase,
          channelId,
        );
        expect(
          channelAccessService.dropHiddenListRows.mock.invocationCallOrder[0],
        ).toBeLessThan(mockDatabase.channel.update.mock.invocationCallOrder[0]);
      });

      it('does not put an actor who cannot see it on the member list', async () => {
        channelAccessService.viewersAmong.mockResolvedValue(new Set());

        await service.update(channelId, { isPrivate: true }, owner);

        expect(mockDatabase.channelMembership.upsert).not.toHaveBeenCalled();
      });

      it('adds no row for an owner outside the community', async () => {
        mockLocks(false, false);

        await service.update(channelId, { isPrivate: true }, owner);

        expect(lockSql()[1]).toContain('"User"');
        expect(mockDatabase.channelMembership.upsert).not.toHaveBeenCalled();
      });

      it("adds no row when the flag doesn't change", async () => {
        mockDatabase.channel.findUnique.mockResolvedValue({
          isPrivate: true,
          communityId: 'community-1',
        });
        mockDatabase.channel.update.mockResolvedValue(
          ChannelFactory.build({ id: channelId, isPrivate: true }),
        );
        mockLocks(true);

        await service.update(
          channelId,
          { name: 'renamed', isPrivate: true },
          manager,
        );

        expect(lockSql()).toHaveLength(1); // no membership lock
        expect(eventEmitter.emitAsync).not.toHaveBeenCalled();
        expect(mockDatabase.channelMembership.upsert).not.toHaveBeenCalled();
      });

      it('is allowed for a top-role holder without checking the member list', async () => {
        permissionsService.getRank.mockResolvedValue({ best: 10, isTop: true });

        await service.update(channelId, { isPrivate: true }, manager);

        expect(mockDatabase.channel.update).toHaveBeenCalled();
        expect(permissionsService.usersRankedAtOrAbove).not.toHaveBeenCalled();
      });

      it('is allowed for the instance owner without any rank check', async () => {
        await service.update(channelId, { isPrivate: true }, owner);

        expect(mockDatabase.channel.update).toHaveBeenCalled();
        expect(permissionsService.getRank).not.toHaveBeenCalled();
      });

      it.each([
        ['through a role', new Set(['admin']), new Set<string>(), true],
        [
          'only as the instance owner',
          new Set(['admin']),
          new Set(['admin']),
          false,
        ],
      ])(
        'private -> public over someone higher who sees it %s',
        async (_name, sees, owners, refused) => {
          mockDatabase.channel.findUnique.mockResolvedValue({
            isPrivate: true,
            communityId: 'community-1',
          });
          permissionsService.usersRankedAtOrAbove.mockResolvedValue(
            new Map([['admin', []]]),
          );
          channelAccessService.viewersAmong.mockResolvedValue(sees);
          permissionsService.instanceOwnerIds.mockResolvedValue(owners);
          mockDatabase.channel.update.mockResolvedValue(
            ChannelFactory.build({ id: channelId, isPrivate: false }),
          );

          const update = service.update(
            channelId,
            { isPrivate: false },
            manager,
          );
          if (refused) await expect(update).rejects.toThrow(ForbiddenException);
          else await update;
        },
      );

      it('private -> public is refused over someone ranked at or above', async () => {
        mockDatabase.channel.findUnique.mockResolvedValue({
          isPrivate: true,
          communityId: 'community-1',
        });
        permissionsService.getRank.mockResolvedValue({
          best: 20,
          isTop: false,
        });
        permissionsService.usersRankedAtOrAbove.mockResolvedValue(
          new Map([['admin', []]]),
        );
        channelAccessService.channelMemberIds.mockResolvedValue(['admin']);

        await expect(
          service.update(channelId, { isPrivate: false }, manager),
        ).rejects.toThrow(ForbiddenException);
        expect(mockDatabase.channel.update).not.toHaveBeenCalled();
      });
    });

    it('should update channel successfully', async () => {
      const channelId = 'channel-123';
      const updateDto = { name: 'updated-channel', isPrivate: true };
      const updatedChannel = ChannelFactory.build({
        ...updateDto,
        id: channelId,
      });

      mockDatabase.channel.update.mockResolvedValue(updatedChannel);

      const result = await service.update(channelId, updateDto, manager);

      expect(result).toEqual(updatedChannel);
      expect(mockDatabase.channel.update).toHaveBeenCalledWith({
        where: { id: channelId },
        data: updateDto,
      });
    });

    it('resyncs the channel room and tells the community when privacy is toggled', async () => {
      const channelId = 'channel-123';
      const updated = ChannelFactory.build({ id: channelId, isPrivate: true });
      mockDatabase.channel.findUnique.mockResolvedValue({
        isPrivate: false,
        communityId: updated.communityId,
      });
      mockDatabase.channel.update.mockResolvedValue(updated);

      await service.update(channelId, { isPrivate: true }, manager);

      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
        RoomEvents.CHANNEL_VISIBILITY_CHANGED,
        { channelId, communityId: updated.communityId },
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        `community:${updated.communityId}`,
        ServerEvents.CHANNEL_PERMISSIONS_UPDATED,
        { communityId: updated.communityId, channelId },
      );
    });

    it('a privacy toggle requires MANAGE_CHANNEL_PERMISSIONS', async () => {
      const channelId = 'channel-123';
      mockDatabase.channel.findUnique.mockResolvedValue({
        isPrivate: true,
        communityId: 'community-1',
      });
      permissionsService.getCommunityActions.mockResolvedValue([
        RbacActions.UPDATE_CHANNEL,
      ]);

      await expect(
        service.update(channelId, { isPrivate: false }, manager),
      ).rejects.toBeInstanceOf(ForbiddenException);
      expect(mockDatabase.channel.update).not.toHaveBeenCalled();
      expect(permissionsService.getCommunityActions).toHaveBeenCalledWith(
        manager.id,
        'community-1',
      );
    });

    it('the instance owner may toggle privacy without the permission', async () => {
      const channelId = 'channel-123';
      const updated = ChannelFactory.build({ id: channelId, isPrivate: false });
      mockDatabase.channel.findUnique.mockResolvedValue({
        isPrivate: true,
        communityId: updated.communityId,
      });
      mockDatabase.channel.update.mockResolvedValue(updated);
      mockLocks(true);

      await expect(
        service.update(channelId, { isPrivate: false }, owner),
      ).resolves.toEqual(updated);
      expect(permissionsService.getCommunityActions).not.toHaveBeenCalled();
    });

    it("edits that don't toggle privacy don't check the permission", async () => {
      const channelId = 'channel-123';
      const updated = ChannelFactory.build({ id: channelId, isPrivate: true });
      mockDatabase.channel.findUnique.mockResolvedValue({
        isPrivate: true,
        communityId: updated.communityId,
      });
      mockDatabase.channel.update.mockResolvedValue(updated);
      mockLocks(true);
      permissionsService.getCommunityActions.mockResolvedValue([]);

      await service.update(
        channelId,
        { name: 'renamed', isPrivate: true },
        manager,
      );

      expect(permissionsService.getCommunityActions).not.toHaveBeenCalled();
      expect(mockDatabase.channel.update).toHaveBeenCalled();
    });

    describe('concurrent visibility changes', () => {
      const channelId = 'channel-123';
      const before = (isPrivate: boolean) =>
        mockDatabase.channel.findUnique.mockResolvedValue({
          isPrivate,
          communityId: 'community-1',
        });

      it('a rename takes no lock, adds no row and sends no visibility event', async () => {
        before(false);
        mockDatabase.channel.update.mockResolvedValue(
          ChannelFactory.build({ id: channelId, isPrivate: true }),
        );

        await service.update(channelId, { name: 'renamed' }, manager);

        expect(mockDatabase.$queryRaw).not.toHaveBeenCalled();
        expect(mockDatabase.channelMembership.upsert).not.toHaveBeenCalled();
        expect(eventEmitter.emitAsync).not.toHaveBeenCalled();
      });

      it('refuses when the locked state differs from both the checked state and the request', async () => {
        before(false); // rights were checked for public -> private...
        mockLocks(true); // ...but it is private now, and the request is "public"

        await expect(
          service.update(channelId, { isPrivate: false }, manager),
        ).rejects.toThrow(
          new ConflictException('The channel just changed. Try again.'),
        );
        expect(mockDatabase.channel.update).not.toHaveBeenCalled();
        expect(mockDatabase.channelMembership.upsert).not.toHaveBeenCalled();
      });

      it('a flip someone else just made is no change of this request: no row, no event', async () => {
        before(false);
        mockLocks(true); // already private when locked; the request asks for private
        mockDatabase.channel.update.mockResolvedValue(
          ChannelFactory.build({ id: channelId, isPrivate: true }),
        );

        await service.update(channelId, { isPrivate: true }, manager);

        expect(mockDatabase.channelMembership.upsert).not.toHaveBeenCalled();
        expect(lockSql()).toHaveLength(1);
        expect(eventEmitter.emitAsync).not.toHaveBeenCalled();
      });

      it('a request that makes it public never adds a row', async () => {
        before(true);
        mockLocks(true);
        mockDatabase.channel.update.mockResolvedValue(
          ChannelFactory.build({ id: channelId, isPrivate: false }),
        );

        await service.update(channelId, { isPrivate: false }, owner);

        expect(mockDatabase.channelMembership.upsert).not.toHaveBeenCalled();
        expect(eventEmitter.emitAsync).toHaveBeenCalled();
      });

      it('adds no row when the actor left the community meanwhile', async () => {
        before(false);
        mockLocks(false, false);
        mockDatabase.channel.update.mockResolvedValue(
          ChannelFactory.build({ id: channelId, isPrivate: true }),
        );

        await service.update(channelId, { isPrivate: true }, owner);

        expect(mockDatabase.channelMembership.upsert).not.toHaveBeenCalled();
      });
    });

    it('should throw ConflictException for duplicate channel name', async () => {
      const channelId = 'channel-123';
      const updateDto = { name: 'general' };

      const duplicateError = { code: 'P2002' };
      mockDatabase.channel.update.mockRejectedValue(duplicateError);

      await expect(
        service.update(channelId, updateDto, manager),
      ).rejects.toThrow(ConflictException);
      await expect(
        service.update(channelId, updateDto, manager),
      ).rejects.toThrow(
        'Channel with this name already exists in the community',
      );
    });

    it('should rethrow non-P2002 errors', async () => {
      const channelId = 'channel-123';
      const updateDto = { name: 'updated-channel' };

      mockDatabase.channel.update.mockRejectedValue(new Error('DB error'));

      await expect(
        service.update(channelId, updateDto, manager),
      ).rejects.toThrow('DB error');
    });
  });

  describe('remove', () => {
    beforeEach(() => {
      // No messages left for the batches that run first
      mockDatabase.message.findMany.mockResolvedValue([]);
    });

    it('should cascade delete channel and related records', async () => {
      const channel = ChannelFactory.build();

      mockDatabase.channel.findUnique.mockResolvedValue(channel);
      mockDatabase.notification.deleteMany.mockResolvedValue({ count: 0 });
      mockDatabase.channelNotificationOverride.deleteMany.mockResolvedValue({
        count: 0,
      });
      mockDatabase.readReceipt.deleteMany.mockResolvedValue({ count: 0 });
      mockDatabase.webhook.deleteMany.mockResolvedValue({ count: 0 });
      mockDatabase.threadSubscriber.deleteMany.mockResolvedValue({ count: 0 });
      mockDatabase.channelMembership.deleteMany.mockResolvedValue({ count: 0 });
      mockDatabase.message.deleteMany.mockResolvedValue({ count: 0 });
      mockDatabase.channel.delete.mockResolvedValue(channel);

      await service.remove(channel.id);

      expect(mockDatabase.notification.deleteMany).toHaveBeenCalledWith({
        where: { channelId: channel.id },
      });
      expect(
        mockDatabase.channelNotificationOverride.deleteMany,
      ).toHaveBeenCalledWith({
        where: { channelId: channel.id },
      });
      expect(mockDatabase.readReceipt.deleteMany).toHaveBeenCalledWith({
        where: { channelId: channel.id },
      });
      expect(mockDatabase.webhook.deleteMany).toHaveBeenCalledWith({
        where: { channelId: channel.id },
      });
      expect(mockDatabase.threadSubscriber.deleteMany).toHaveBeenCalledWith({
        where: { parentMessage: { channelId: channel.id } },
      });
      expect(mockDatabase.channelMembership.deleteMany).toHaveBeenCalledWith({
        where: { channelId: channel.id },
      });
      expect(mockDatabase.message.deleteMany).toHaveBeenCalledWith({
        where: { channelId: channel.id },
      });
      expect(mockDatabase.channel.delete).toHaveBeenCalledWith({
        where: { id: channel.id },
      });
      expect(eventEmitter.emit).toHaveBeenCalledWith(
        RoomEvents.CHANNEL_DELETED,
        { channelId: channel.id, type: channel.type },
      );
    });

    it('tells clients only once the channel is deleted', async () => {
      const channel = ChannelFactory.build();
      mockDatabase.channel.findUnique.mockResolvedValue(channel);
      mockDatabase.channel.delete.mockRejectedValueOnce(new Error('timeout'));

      await expect(service.remove(channel.id)).rejects.toThrow();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();

      await service.remove(channel.id);
      expect(
        jest.mocked(websocketService.sendToRoom).mock.invocationCallOrder[0],
      ).toBeGreaterThan(
        mockDatabase.channel.delete.mock.invocationCallOrder[1],
      );
    });

    it('emits the channel type for a deleted voice channel after the database delete', async () => {
      const channel = ChannelFactory.buildVoice();

      mockDatabase.channel.findUnique.mockResolvedValue(channel);
      mockDatabase.channel.delete.mockResolvedValue(channel);

      await service.remove(channel.id);

      expect(eventEmitter.emit).toHaveBeenCalledWith(
        RoomEvents.CHANNEL_DELETED,
        { channelId: channel.id, type: ChannelType.VOICE },
      );
      expect(eventEmitter.emit.mock.invocationCallOrder[0]).toBeGreaterThan(
        mockDatabase.channel.delete.mock.invocationCallOrder[0],
      );
    });

    it('should throw NotFoundException when channel not found', async () => {
      mockDatabase.channel.findUnique.mockResolvedValue(null);

      await expect(service.remove('nonexistent')).rejects.toThrow(
        NotFoundException,
      );
    });

    it('refuses to delete general', async () => {
      const channel = ChannelFactory.build({ name: 'general' });
      mockDatabase.channel.findUnique.mockResolvedValue(channel);

      await expect(service.remove(channel.id)).rejects.toThrow(
        ForbiddenException,
      );
      await expect(service.remove(channel.id)).rejects.toThrow(
        "The general channel can't be deleted: new members are added to it.",
      );
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      expect(mockDatabase.$transaction).not.toHaveBeenCalled();
      expect(mockDatabase.channel.delete).not.toHaveBeenCalled();
      expect(eventEmitter.emit).not.toHaveBeenCalled();
    });

    it('deletes General', async () => {
      const channel = ChannelFactory.build({ name: 'General' });
      mockDatabase.channel.findUnique.mockResolvedValue(channel);
      mockDatabase.channel.delete.mockResolvedValue(channel);

      await service.remove(channel.id);

      expect(mockDatabase.channel.delete).toHaveBeenCalledWith({
        where: { id: channel.id },
      });
      expect(eventEmitter.emit).toHaveBeenCalledWith(
        RoomEvents.CHANNEL_DELETED,
        { channelId: channel.id, type: channel.type },
      );
    });
  });

  describe('createDefaultGeneralChannel', () => {
    it('should create general channel without transaction', async () => {
      const communityId = 'community-123';
      const userId = 'user-456';
      const generalChannel = ChannelFactory.build({
        name: 'general',
        communityId,
        type: ChannelType.TEXT,
        isPrivate: false,
      });

      mockDatabase.channel.create.mockResolvedValue(generalChannel);
      mockDatabase.channelMembership.create.mockResolvedValue({
        userId,
        channelId: generalChannel.id,
      });

      const result = await service.createDefaultGeneralChannel(
        communityId,
        userId,
      );

      expect(result).toEqual(generalChannel);
      expect(mockDatabase.channel.create).toHaveBeenCalledWith({
        data: {
          name: 'general',
          communityId,
          type: ChannelType.TEXT,
          isPrivate: false,
        },
      });
      expect(mockDatabase.channelMembership.create).toHaveBeenCalledWith({
        data: {
          userId,
          channelId: generalChannel.id,
        },
      });
    });

    it('should create general channel with transaction', async () => {
      const communityId = 'community-123';
      const userId = 'user-456';
      const generalChannel = ChannelFactory.build({
        name: 'general',
        communityId,
        type: ChannelType.TEXT,
        isPrivate: false,
      });

      const mockTx = {
        channel: {
          create: jest.fn().mockResolvedValue(generalChannel),
        },
        channelMembership: {
          create: jest
            .fn()
            .mockResolvedValue({ userId, channelId: generalChannel.id }),
        },
      };

      const result = await service.createDefaultGeneralChannel(
        communityId,
        userId,
        mockTx as any,
      );

      expect(result).toEqual(generalChannel);
      expect(mockTx.channel.create).toHaveBeenCalledWith({
        data: {
          name: 'general',
          communityId,
          type: ChannelType.TEXT,
          isPrivate: false,
        },
      });
      expect(mockDatabase.channel.create).not.toHaveBeenCalled();
    });

    it('should rethrow errors', async () => {
      const communityId = 'community-123';
      const userId = 'user-456';

      mockDatabase.channel.create.mockRejectedValue(
        new Error('Channel creation failed'),
      );

      await expect(
        service.createDefaultGeneralChannel(communityId, userId),
      ).rejects.toThrow('Channel creation failed');
    });
  });

  describe('addUserToGeneralChannel', () => {
    const communityId = 'community-123';
    const userId = 'user-456';
    const general = () =>
      ChannelFactory.build({ name: 'general', communityId });

    // $queryRaw answers the channel lock, the user lock, then the membership lock
    const locks = (
      channel: unknown,
      membership: unknown,
      user = [{ id: 'u' }],
    ) =>
      mockDatabase.$queryRaw
        .mockResolvedValueOnce(channel)
        .mockResolvedValueOnce(user)
        .mockResolvedValueOnce(membership);

    it('adds the user under shared locks, in the order channel, user, membership', async () => {
      const channel = general();
      mockDatabase.channel.findFirst.mockResolvedValue(channel);
      locks([{ isPrivate: false }], [{ id: 'm' }]);

      await service.addUserToGeneralChannel(communityId, userId);

      expect(mockDatabase.$queryRaw).toHaveBeenCalledTimes(3);
      const sql = mockDatabase.$queryRaw.mock.calls.map((c: any) =>
        c[0].join('?'),
      );
      expect(sql[0]).toContain('"Channel"');
      expect(sql[0]).toContain('FOR SHARE');
      expect(sql[1]).toContain('"User"');
      expect(sql[1]).toContain('FOR KEY SHARE');
      expect(sql[2]).toContain('"Membership"');
      expect(sql[2]).toContain('FOR SHARE');
      expect(mockDatabase.channelMembership.createMany).toHaveBeenCalledWith({
        data: [{ userId, channelId: channel.id }],
        skipDuplicates: true,
      });
    });

    it('always runs in a transaction of its own', async () => {
      mockDatabase.channel.findFirst.mockResolvedValue(null);
      await service.addUserToGeneralChannel(communityId, userId);
      expect(mockDatabase.$transaction).toHaveBeenCalledTimes(1);
    });

    it('does nothing if the user row is gone', async () => {
      mockDatabase.channel.findFirst.mockResolvedValue(general());
      locks([{ isPrivate: false }], [{ id: 'm' }], []);

      await service.addUserToGeneralChannel(communityId, userId);

      expect(mockDatabase.channelMembership.createMany).not.toHaveBeenCalled();
    });

    it('does nothing if there is no general channel', async () => {
      mockDatabase.channel.findFirst.mockResolvedValue(null);

      await service.addUserToGeneralChannel(communityId, userId);

      expect(mockDatabase.$queryRaw).not.toHaveBeenCalled();
      expect(mockDatabase.channelMembership.createMany).not.toHaveBeenCalled();
    });

    it("doesn't add a new member to a general that is private once locked", async () => {
      mockDatabase.channel.findFirst.mockResolvedValue(general());
      locks([{ isPrivate: true }], [{ id: 'm' }]);

      await service.addUserToGeneralChannel(communityId, userId);

      expect(mockDatabase.$queryRaw).toHaveBeenCalledTimes(1);
      expect(mockDatabase.channelMembership.createMany).not.toHaveBeenCalled();
    });

    it('does nothing if the general channel is gone once locked', async () => {
      mockDatabase.channel.findFirst.mockResolvedValue(general());
      locks([], [{ id: 'm' }]);

      await service.addUserToGeneralChannel(communityId, userId);

      expect(mockDatabase.channelMembership.createMany).not.toHaveBeenCalled();
    });

    it('does nothing if the user is not a member of the community', async () => {
      mockDatabase.channel.findFirst.mockResolvedValue(general());
      locks([{ isPrivate: false }], []);

      await service.addUserToGeneralChannel(communityId, userId);

      expect(mockDatabase.channelMembership.createMany).not.toHaveBeenCalled();
    });

    it('skips duplicates instead of failing, so an existing row is no error', async () => {
      mockDatabase.channel.findFirst.mockResolvedValue(general());
      locks([{ isPrivate: false }], [{ id: 'm' }]);
      mockDatabase.channelMembership.createMany.mockResolvedValue({ count: 0 });

      await expect(
        service.addUserToGeneralChannel(communityId, userId),
      ).resolves.toBeUndefined();
      expect(mockDatabase.channelMembership.create).not.toHaveBeenCalled();
    });

    it('should rethrow errors', async () => {
      mockDatabase.channel.findFirst.mockRejectedValue(new Error('DB error'));

      await expect(
        service.addUserToGeneralChannel(communityId, userId),
      ).rejects.toThrow('DB error');
    });
  });

  describe('findMentionableChannels', () => {
    it('returns the channels the user can see', async () => {
      const communityId = 'community-123';
      const userId = 'user-456';
      const publicChannel = ChannelFactory.build({
        communityId,
        isPrivate: false,
        name: 'general',
      });
      const privateChannel = ChannelFactory.build({
        communityId,
        isPrivate: true,
        name: 'private',
      });

      const channels = [publicChannel, privateChannel];
      mockDatabase.channel.findMany.mockResolvedValue(channels);

      const result = await service.findMentionableChannels(communityId, userId);

      channelAccessService.visibleChannelIds.mockResolvedValue([
        publicChannel.id,
      ]);
      mockDatabase.channel.findMany.mockResolvedValue([publicChannel]);

      const visibleResult = await service.findMentionableChannels(
        communityId,
        userId,
      );

      expect(result).toEqual(channels);
      expect(visibleResult).toEqual([publicChannel]);
      expect(channelAccessService.visibleChannelIds).toHaveBeenCalledWith(
        userId,
        communityId,
      );
      expect(mockDatabase.channel.findMany).toHaveBeenLastCalledWith({
        where: { communityId, id: { in: [publicChannel.id] } },
        orderBy: {
          name: 'asc',
        },
      });
    });

    it('should return empty array when no mentionable channels exist', async () => {
      const communityId = 'community-123';
      const userId = 'user-456';

      mockDatabase.channel.findMany.mockResolvedValue([]);

      const result = await service.findMentionableChannels(communityId, userId);

      expect(result).toEqual([]);
    });

    it('should sort channels by name', async () => {
      const communityId = 'community-123';
      const userId = 'user-456';
      const channels = [
        ChannelFactory.build({ name: 'announcements' }),
        ChannelFactory.build({ name: 'general' }),
        ChannelFactory.build({ name: 'chat' }),
      ];

      mockDatabase.channel.findMany.mockResolvedValue(channels);

      await service.findMentionableChannels(communityId, userId);

      expect(mockDatabase.channel.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          orderBy: {
            name: 'asc',
          },
        }),
      );
    });

    it('should rethrow errors', async () => {
      const communityId = 'community-123';
      const userId = 'user-456';

      mockDatabase.channel.findMany.mockRejectedValue(new Error('DB error'));

      await expect(
        service.findMentionableChannels(communityId, userId),
      ).rejects.toThrow('DB error');
    });
  });
});
