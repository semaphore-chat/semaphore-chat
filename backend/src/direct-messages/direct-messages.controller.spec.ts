import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { DirectMessagesController } from './direct-messages.controller';
import { DirectMessagesService } from './direct-messages.service';
import { DirectMessageGroupFactory, UserFactory } from '@/test-utils';
import { CreateDmGroupDto } from './dto/create-dm-group.dto';
import { AddMembersDto } from './dto/add-members.dto';

describe('DirectMessagesController', () => {
  let controller: DirectMessagesController;
  let directMessagesService: Mocked<DirectMessagesService>;

  const mockUser = UserFactory.build();
  const mockRequest = {
    user: { id: mockUser.id },
  };

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(
      DirectMessagesController,
    ).compile();

    controller = unit;
    directMessagesService = unitRef.get(DirectMessagesService);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(controller).toBeDefined();
  });

  describe('findUserDmGroups', () => {
    it('should return all DM groups for the user', async () => {
      const mockDmGroups = [
        DirectMessageGroupFactory.build(),
        DirectMessageGroupFactory.build(),
      ];

      directMessagesService.findUserDmGroups.mockResolvedValue(
        mockDmGroups as any,
      );

      const result = await controller.findUserDmGroups(mockRequest);

      expect(result).toEqual(mockDmGroups);
      expect(directMessagesService.findUserDmGroups).toHaveBeenCalledWith(
        mockUser.id,
      );
    });

    it('should return empty array when user has no DM groups', async () => {
      directMessagesService.findUserDmGroups.mockResolvedValue([]);

      const result = await controller.findUserDmGroups(mockRequest);

      expect(result).toEqual([]);
    });
  });

  describe('createDmGroup', () => {
    it('should create a DM group with provided members', async () => {
      const createDto: CreateDmGroupDto = {
        userIds: ['user-1', 'user-2'],
        isGroup: true,
        name: 'Test Group',
      };

      const mockDmGroup = DirectMessageGroupFactory.build({
        name: 'Test Group',
        isGroup: true,
      });

      directMessagesService.createDmGroup.mockResolvedValue(mockDmGroup as any);

      const result = await controller.createDmGroup(createDto, mockRequest);

      expect(result).toEqual(mockDmGroup);
      expect(directMessagesService.createDmGroup).toHaveBeenCalledWith(
        createDto,
        mockUser.id,
      );
    });

    it('should create a direct 1:1 DM', async () => {
      const createDto: CreateDmGroupDto = {
        userIds: ['user-1'],
        isGroup: false,
      };

      const mockDmGroup = DirectMessageGroupFactory.build({
        isGroup: false,
        name: null,
      });

      directMessagesService.createDmGroup.mockResolvedValue(mockDmGroup as any);

      const result = await controller.createDmGroup(createDto, mockRequest);

      expect(result).toEqual(mockDmGroup);
      expect(result.isGroup).toBe(false);
    });
  });

  describe('findDmGroup', () => {
    it('should return a specific DM group', async () => {
      const dmGroupId = 'dm-group-123';
      const mockDmGroup = DirectMessageGroupFactory.build({ id: dmGroupId });

      directMessagesService.findDmGroup.mockResolvedValue(mockDmGroup as any);

      const result = await controller.findDmGroup(dmGroupId, mockRequest);

      expect(result).toEqual(mockDmGroup);
      expect(directMessagesService.findDmGroup).toHaveBeenCalledWith(
        dmGroupId,
        mockUser.id,
      );
    });
  });

  describe('findSealedMessages', () => {
    it('clamps the page size and passes the cursor through', async () => {
      directMessagesService.findSealedMessages.mockResolvedValue({
        messages: [],
      });

      await expect(
        controller.findSealedMessages('dm-1', mockRequest, 1000, 'token-1'),
      ).resolves.toEqual({ messages: [] });
      expect(directMessagesService.findSealedMessages).toHaveBeenCalledWith(
        'dm-1',
        mockUser.id,
        'token-1',
        500,
      );

      await controller.findSealedMessages('dm-1', mockRequest, 25, '');
      expect(directMessagesService.findSealedMessages).toHaveBeenLastCalledWith(
        'dm-1',
        mockUser.id,
        undefined,
        25,
      );
    });
  });

  describe('addMembers', () => {
    it('should add members to a DM group', async () => {
      const dmGroupId = 'dm-group-123';
      const addMembersDto: AddMembersDto = {
        userIds: ['user-3', 'user-4'],
      };

      const mockDmGroup = DirectMessageGroupFactory.build({
        id: dmGroupId,
        isGroup: true,
      });

      directMessagesService.addMembers.mockResolvedValue(mockDmGroup as any);

      const result = await controller.addMembers(
        dmGroupId,
        addMembersDto,
        mockRequest,
      );

      expect(result).toEqual(mockDmGroup);
      expect(directMessagesService.addMembers).toHaveBeenCalledWith(
        dmGroupId,
        addMembersDto,
        mockUser.id,
      );
    });
  });

  describe('leaveDmGroup', () => {
    it('should allow user to leave a DM group', async () => {
      const dmGroupId = 'dm-group-123';

      directMessagesService.leaveDmGroup.mockResolvedValue(undefined);

      await controller.leaveDmGroup(dmGroupId, mockRequest);

      expect(directMessagesService.leaveDmGroup).toHaveBeenCalledWith(
        dmGroupId,
        mockUser.id,
      );
    });

    it('should return void when successfully leaving', async () => {
      const dmGroupId = 'dm-group-123';

      directMessagesService.leaveDmGroup.mockResolvedValue(undefined);

      const result = await controller.leaveDmGroup(dmGroupId, mockRequest);

      expect(result).toBeUndefined();
    });
  });
});
