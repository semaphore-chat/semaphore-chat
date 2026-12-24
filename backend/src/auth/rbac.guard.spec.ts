import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { RbacGuard } from './rbac.guard';
import { PermissionsService } from '@/roles/permissions.service';
import { Reflector } from '@nestjs/core';
import { RbacActions, InstanceRole } from '@prisma/client';
import {
  UserFactory,
  createMockHttpExecutionContext,
  createMockWsExecutionContext,
} from '@/test-utils';
import { ResourceIdSource, RbacResourceType } from './rbac-resource.decorator';
import { IS_PUBLIC_KEY } from './public.decorator';

describe('RbacGuard', () => {
  let guard: RbacGuard;
  let permissionsService: Mocked<PermissionsService>;
  let reflector: Mocked<Reflector>;

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(RbacGuard).compile();

    guard = unit;
    permissionsService = unitRef.get(PermissionsService);
    reflector = unitRef.get(Reflector);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('No RBAC actions required', () => {
    const check = async (mark?: string, isPublic?: boolean) => {
      const context = createMockHttpExecutionContext({
        user: UserFactory.build(),
      });
      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockImplementation((key) =>
          key === IS_PUBLIC_KEY ? isPublic : undefined,
        );
      jest.spyOn(reflector, 'get').mockReturnValue(mark);
      jest.mocked(context.getHandler).mockReturnValue(function handler() {});
      jest.mocked(context.getClass).mockReturnValue(class Controller {});
      const result = await guard.canActivate(context);
      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).not.toHaveBeenCalled();
      return result;
    };

    it('refuses a handler that says nothing', async () => {
      await expect(check()).resolves.toBe(false);
    });

    it('allows a handler marked as checked elsewhere', async () => {
      await expect(check('own user id only')).resolves.toBe(true);
    });

    it('allows a public handler', async () => {
      await expect(check(undefined, true)).resolves.toBe(true);
    });
  });

  describe('a declared resource the request does not name', () => {
    const check = async (
      data: unknown,
      role: InstanceRole = InstanceRole.USER,
    ) => {
      const context = createMockWsExecutionContext({
        client: { handshake: { user: UserFactory.build({ role }) } },
        data: data as Record<string, unknown>,
      });
      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.CREATE_MESSAGE])
        .mockReturnValueOnce({
          type: RbacResourceType.CHANNEL,
          idKey: 'channelId',
          source: ResourceIdSource.PAYLOAD,
        });
      permissionsService.verifyActionsForUserAndResource.mockResolvedValue(
        true,
      );
      return guard.canActivate(context);
    };

    it.each([
      ['missing', {}],
      ['null', { channelId: null }],
      ['empty', { channelId: '' }],
      ['not text', { channelId: { not: 'x' } }],
    ])('refuses an id that is %s', async (_name, data) => {
      await expect(check(data)).resolves.toBe(false);
      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).not.toHaveBeenCalled();
    });

    it('leaves an instance owner to validation, which names what is missing', async () => {
      await expect(check({}, InstanceRole.OWNER)).resolves.toBe(true);
    });
  });

  describe('Owner bypass', () => {
    it('should bypass RBAC check for instance owners', async () => {
      const owner = UserFactory.buildOwner();
      const context = createMockHttpExecutionContext({ user: owner });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.DELETE_MESSAGE]) // Required actions
        .mockReturnValueOnce(undefined); // No resource options

      const result = await guard.canActivate(context);

      expect(result).toBe(true);
      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).not.toHaveBeenCalled();
    });

    it.each([
      [RbacResourceType.CHANNEL, 'channelId'],
      [RbacResourceType.COMMUNITY, 'communityId'],
      [RbacResourceType.MESSAGE, 'id'],
    ])(
      'still bypasses for an owner on a %s that is not a DM',
      async (type, idKey) => {
        const owner = UserFactory.buildOwner();
        const context = createMockHttpExecutionContext({
          user: owner,
          params: { [idKey]: 'resource-1' },
        });
        jest
          .spyOn(reflector, 'getAllAndOverride')
          .mockReturnValueOnce([RbacActions.READ_MESSAGE])
          .mockReturnValueOnce({ type, idKey, source: ResourceIdSource.PARAM });
        permissionsService.isDirectMessageResource.mockResolvedValue(false);

        await expect(guard.canActivate(context)).resolves.toBe(true);
        expect(permissionsService.isDirectMessageResource).toHaveBeenCalledWith(
          type,
          'resource-1',
        );
        expect(
          permissionsService.verifyActionsForUserAndResource,
        ).not.toHaveBeenCalled();
      },
    );

    it.each([
      [RbacResourceType.DM_GROUP, 'groupId'],
      [RbacResourceType.MESSAGE, 'id'],
    ])(
      'makes an owner pass the membership check on a DM %s',
      async (type, idKey) => {
        const owner = UserFactory.buildOwner();
        const context = createMockHttpExecutionContext({
          user: owner,
          params: { [idKey]: 'dm-resource' },
        });
        jest
          .spyOn(reflector, 'getAllAndOverride')
          .mockReturnValueOnce([RbacActions.READ_MESSAGE])
          .mockReturnValueOnce({ type, idKey, source: ResourceIdSource.PARAM });
        permissionsService.isDirectMessageResource.mockResolvedValue(true);
        permissionsService.verifyActionsForUserAndResource.mockResolvedValue(
          false,
        );

        await expect(guard.canActivate(context)).resolves.toBe(false);
        expect(
          permissionsService.verifyActionsForUserAndResource,
        ).toHaveBeenCalledWith(owner.id, 'dm-resource', type, [
          RbacActions.READ_MESSAGE,
        ]);
      },
    );

    it('should not bypass for non-owner users', async () => {
      const user = UserFactory.build({ role: InstanceRole.USER });
      const context = createMockHttpExecutionContext({ user });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.CREATE_MESSAGE])
        .mockReturnValueOnce(undefined);

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await guard.canActivate(context);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalled();
    });
  });

  describe('No user authenticated', () => {
    it('should deny access when no user is authenticated', async () => {
      // Create context with explicit null user in request

      const mockContext = {
        switchToHttp: jest.fn().mockReturnValue({
          getRequest: jest.fn().mockReturnValue({ user: undefined }),
        }),
        getType: jest.fn().mockReturnValue('http'),
        getHandler: jest.fn(),
        getClass: jest.fn(),
      } as any;

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.READ_MESSAGE])
        .mockReturnValueOnce(undefined);

      const result = await guard.canActivate(mockContext);

      expect(result).toBe(false);
      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).not.toHaveBeenCalled();
    });
  });

  describe('HTTP context - Resource ID extraction', () => {
    it('should extract resource ID from request body', async () => {
      const user = UserFactory.build();
      const channelId = 'channel-123';
      const context = createMockHttpExecutionContext({
        user,
        body: { channelId },
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.CREATE_MESSAGE])
        .mockReturnValueOnce({
          type: RbacResourceType.CHANNEL,
          idKey: 'channelId',
          source: ResourceIdSource.BODY,
        });

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await guard.canActivate(context);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalledWith(user.id, channelId, RbacResourceType.CHANNEL, [
        RbacActions.CREATE_MESSAGE,
      ]);
    });

    it('should extract resource ID from request params', async () => {
      const user = UserFactory.build();
      const messageId = 'msg-456';
      const context = createMockHttpExecutionContext({
        user,
        params: { messageId },
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.DELETE_MESSAGE])
        .mockReturnValueOnce({
          type: RbacResourceType.MESSAGE,
          idKey: 'messageId',
          source: ResourceIdSource.PARAM,
        });

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await guard.canActivate(context);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalledWith(user.id, messageId, RbacResourceType.MESSAGE, [
        RbacActions.DELETE_MESSAGE,
      ]);
    });

    it('should extract resource ID from query parameters', async () => {
      const user = UserFactory.build();
      const communityId = 'comm-789';
      const context = createMockHttpExecutionContext({
        user,
        query: { communityId },
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.READ_COMMUNITY])
        .mockReturnValueOnce({
          type: RbacResourceType.COMMUNITY,
          idKey: 'communityId',
          source: ResourceIdSource.QUERY,
        });

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await guard.canActivate(context);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalledWith(user.id, communityId, RbacResourceType.COMMUNITY, [
        RbacActions.READ_COMMUNITY,
      ]);
    });
  });

  describe('WebSocket context', () => {
    it('should extract user from WebSocket handshake', async () => {
      const user = UserFactory.build();
      const client = {
        id: 'socket-123',
        handshake: { user },
      };
      const context = createMockWsExecutionContext({ user, client });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.CREATE_MESSAGE])
        .mockReturnValueOnce(undefined);

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      const result = await guard.canActivate(context);

      expect(result).toBe(true);
    });

    it('should extract resource ID from WebSocket payload', async () => {
      const user = UserFactory.build();
      const channelId = 'channel-ws-123';
      const client = {
        id: 'socket-456',
        handshake: { user },
      };
      const data = { channelId, content: 'Hello' };

      const context = createMockWsExecutionContext({
        user,
        client,
        data,
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.CREATE_MESSAGE])
        .mockReturnValueOnce({
          type: RbacResourceType.CHANNEL,
          idKey: 'channelId',
          source: ResourceIdSource.PAYLOAD,
        });

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await guard.canActivate(context);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalledWith(user.id, channelId, RbacResourceType.CHANNEL, [
        RbacActions.CREATE_MESSAGE,
      ]);
    });

    it('should handle TEXT_PAYLOAD source for WebSocket', async () => {
      const user = UserFactory.build();
      const textPayload = 'direct-text-data';
      const client = {
        id: 'socket-789',
        handshake: { user },
      };

      const context = createMockWsExecutionContext({
        user,
        client,
        data: textPayload,
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.READ_MESSAGE])
        .mockReturnValueOnce({
          type: RbacResourceType.MESSAGE,
          idKey: 'messageId',
          source: ResourceIdSource.TEXT_PAYLOAD,
        });

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await guard.canActivate(context);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalledWith(user.id, textPayload, RbacResourceType.MESSAGE, [
        RbacActions.READ_MESSAGE,
      ]);
    });

    it('should deny access when WebSocket client has no user in handshake', async () => {
      const client = {
        id: 'socket-no-user',
        handshake: {},
      };
      const context = createMockWsExecutionContext({ client });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.CREATE_MESSAGE])
        .mockReturnValueOnce(undefined);

      const result = await guard.canActivate(context);

      expect(result).toBe(false);
    });
  });

  describe('Multiple RBAC actions', () => {
    it('should verify multiple required actions', async () => {
      const user = UserFactory.build();
      const context = createMockHttpExecutionContext({ user });

      const multipleActions = [
        RbacActions.CREATE_MESSAGE,
        RbacActions.READ_CHANNEL,
      ];

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce(multipleActions)
        .mockReturnValueOnce(undefined);

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await guard.canActivate(context);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalledWith(user.id, undefined, undefined, multipleActions);
    });
  });

  describe('Any-of actions (RequiredAnyActions)', () => {
    const community = {
      type: RbacResourceType.COMMUNITY,
      idKey: 'communityId',
      source: ResourceIdSource.PARAM,
    };

    it('allows access when the user holds one of them', async () => {
      const user = UserFactory.build();
      const context = createMockHttpExecutionContext({
        user,
        params: { communityId: 'community-1' },
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([]) // No all-of actions
        .mockReturnValueOnce(community)
        .mockReturnValueOnce([
          RbacActions.VIEW_BAN_LIST,
          RbacActions.TIMEOUT_USER,
        ]);

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValueOnce(false)
        .mockResolvedValueOnce(true);

      await expect(guard.canActivate(context)).resolves.toBe(true);
      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenNthCalledWith(
        1,
        user.id,
        'community-1',
        RbacResourceType.COMMUNITY,
        [RbacActions.VIEW_BAN_LIST],
      );
      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenNthCalledWith(
        2,
        user.id,
        'community-1',
        RbacResourceType.COMMUNITY,
        [RbacActions.TIMEOUT_USER],
      );
    });

    it('denies access when the user holds none of them', async () => {
      const user = UserFactory.build();
      const context = createMockHttpExecutionContext({
        user,
        params: { communityId: 'community-1' },
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([])
        .mockReturnValueOnce(community)
        .mockReturnValueOnce([
          RbacActions.VIEW_BAN_LIST,
          RbacActions.TIMEOUT_USER,
        ]);

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(false);

      await expect(guard.canActivate(context)).resolves.toBe(false);
    });

    it('still bypasses for the instance owner', async () => {
      const owner = UserFactory.buildOwner();
      const context = createMockHttpExecutionContext({
        user: owner,
        params: { communityId: 'community-1' },
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([])
        .mockReturnValueOnce(community)
        .mockReturnValueOnce([
          RbacActions.VIEW_BAN_LIST,
          RbacActions.TIMEOUT_USER,
        ]);
      permissionsService.isDirectMessageResource.mockResolvedValue(false);

      await expect(guard.canActivate(context)).resolves.toBe(true);
      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).not.toHaveBeenCalled();
    });
  });

  describe('Permission denial', () => {
    it('should deny access when user lacks required permissions', async () => {
      const user = UserFactory.build();
      const context = createMockHttpExecutionContext({ user });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.DELETE_COMMUNITY])
        .mockReturnValueOnce(undefined);

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(false);

      const result = await guard.canActivate(context);

      expect(result).toBe(false);
    });
  });

  describe('No resource options', () => {
    it('should verify actions without resource context', async () => {
      const user = UserFactory.build();
      const context = createMockHttpExecutionContext({ user });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.CREATE_COMMUNITY])
        .mockReturnValueOnce(undefined); // No resource options

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await guard.canActivate(context);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalledWith(user.id, undefined, undefined, [
        RbacActions.CREATE_COMMUNITY,
      ]);
    });
  });

  describe('Edge cases', () => {
    it('refuses a request that leaves out the declared id', async () => {
      const user = UserFactory.build();
      const context = createMockHttpExecutionContext({
        user,
        body: {}, // No channelId in body
      });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.CREATE_MESSAGE])
        .mockReturnValueOnce({
          type: RbacResourceType.CHANNEL,
          idKey: 'channelId',
          source: ResourceIdSource.BODY,
        });

      jest
        .spyOn(permissionsService, 'verifyActionsForUserAndResource')
        .mockResolvedValue(true);

      await expect(guard.canActivate(context)).resolves.toBe(false);

      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).not.toHaveBeenCalled();
    });

    it('should handle null user gracefully', async () => {
      const context = createMockHttpExecutionContext({ user: null });

      jest
        .spyOn(reflector, 'getAllAndOverride')
        .mockReturnValueOnce([RbacActions.READ_MESSAGE])
        .mockReturnValueOnce(undefined);

      const result = await guard.canActivate(context);

      expect(result).toBe(false);
    });
  });
});
