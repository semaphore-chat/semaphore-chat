import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { PresenceGateway } from './presence.gateway';
import { PresenceService } from './presence.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';

describe('PresenceGateway', () => {
  let gateway: PresenceGateway;
  let presenceService: Mocked<PresenceService>;
  let websocketService: Mocked<WebsocketService>;

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(PresenceGateway).compile();

    gateway = unit;
    presenceService = unitRef.get(PresenceService);
    websocketService = unitRef.get(WebsocketService);
    presenceService.updateStatus.mockResolvedValue({
      changed: false,
      status: 'online',
    });
    presenceService.presenceAudienceRooms.mockResolvedValue([]);
    presenceService.currentStatus.mockResolvedValue('online');
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(gateway).toBeDefined();
  });

  it('should have services', () => {
    expect(presenceService).toBeDefined();
    expect(websocketService).toBeDefined();
  });

  describe('afterInit', () => {
    it('should log initialization', () => {
      const loggerSpy = jest.spyOn(gateway['logger'], 'log');
      const mockServer = {} as any;

      gateway.afterInit(mockServer);

      expect(loggerSpy).toHaveBeenCalledWith('PresenceGateway initialized');
    });
  });

  describe('handleConnection', () => {
    it('should log client connection', () => {
      const loggerSpy = jest.spyOn(gateway['logger'], 'debug');
      const mockClient = { id: 'test-socket-id' } as any;

      gateway.handleConnection(mockClient);

      expect(loggerSpy).toHaveBeenCalledWith(
        'Client connected to PresenceGateway: test-socket-id',
      );
    });

    it('should handle multiple connections', () => {
      const loggerSpy = jest.spyOn(gateway['logger'], 'debug');

      gateway.handleConnection({ id: 'socket-1' } as any);
      gateway.handleConnection({ id: 'socket-2' } as any);
      gateway.handleConnection({ id: 'socket-3' } as any);

      expect(loggerSpy).toHaveBeenCalledTimes(3);
      expect(loggerSpy).toHaveBeenCalledWith(
        'Client connected to PresenceGateway: socket-1',
      );
      expect(loggerSpy).toHaveBeenCalledWith(
        'Client connected to PresenceGateway: socket-2',
      );
      expect(loggerSpy).toHaveBeenCalledWith(
        'Client connected to PresenceGateway: socket-3',
      );
    });
  });

  describe('handleMessage (PRESENCE_ONLINE)', () => {
    it('adds the connection, marks it seen and broadcasts userOnline with status on the first connection', async () => {
      const mockClient = {
        id: 'socket-123',
        handshake: {
          user: {
            id: 'user-123',
            username: 'testuser',
            displayName: 'Test User',
            avatarUrl: 'https://example.com/avatar.jpg',
          },
        },
      } as any;

      presenceService.addConnection.mockResolvedValue(true);
      presenceService.updateStatus.mockResolvedValue({
        changed: true,
        status: 'online',
      });
      presenceService.presenceAudienceRooms.mockResolvedValue([
        'community:c1',
        'dm:g1',
        'user:f1',
      ]);

      const result = await gateway.handleMessage(mockClient);

      expect(result).toBe('ACK');
      expect(presenceService.addConnection).toHaveBeenCalledWith(
        'user-123',
        'socket-123',
        60,
      );
      expect(presenceService.setConnectionIdle).toHaveBeenCalledWith(
        'user-123',
        'socket-123',
        false,
      );
      expect(presenceService.touchSeen).toHaveBeenCalledWith(
        'user-123',
        'socket-123',
      );
      expect(presenceService.updateStatus).toHaveBeenCalledWith('user-123');
      expect(websocketService.sendToRooms).toHaveBeenCalledWith(
        ['community:c1', 'dm:g1', 'user:f1'],
        ServerEvents.USER_ONLINE,
        {
          userId: 'user-123',
          username: 'testuser',
          displayName: 'Test User',
          avatarUrl: 'https://example.com/avatar.jpg',
          status: 'online',
        },
      );
      expect(websocketService.sendToAll).not.toHaveBeenCalled();
    });

    it('broadcasts userOnline with status idle when the status flips to idle', async () => {
      const mockClient = {
        id: 'socket-idle-flip',
        handshake: {
          user: {
            id: 'user-idle-flip',
            username: 'flip',
            displayName: 'Flip',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.addConnection.mockResolvedValue(false);
      presenceService.updateStatus.mockResolvedValue({
        changed: true,
        status: 'idle',
      });
      presenceService.presenceAudienceRooms.mockResolvedValue(['community:c1']);
      presenceService.currentStatus.mockResolvedValue('idle');

      await gateway.handleMessage(mockClient, { idle: true });

      expect(websocketService.sendToRooms).toHaveBeenCalledWith(
        ['community:c1'],
        ServerEvents.USER_ONLINE,
        expect.objectContaining({ userId: 'user-idle-flip', status: 'idle' }),
      );
    });

    it('does not broadcast when the status did not change', async () => {
      const mockClient = {
        id: 'socket-456',
        handshake: {
          user: {
            id: 'user-456',
            username: 'existinguser',
            displayName: 'Existing User',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.addConnection.mockResolvedValue(false);
      presenceService.updateStatus.mockResolvedValue({
        changed: false,
        status: 'online',
      });

      const result = await gateway.handleMessage(mockClient);

      expect(result).toBe('ACK');
      expect(presenceService.updateStatus).toHaveBeenCalledWith('user-456');
      expect(websocketService.sendToAll).not.toHaveBeenCalled();
      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
    });

    it('should not emit when the user has no communities, friends or DMs', async () => {
      const mockClient = {
        id: 'socket-loner',
        handshake: {
          user: {
            id: 'loner',
            username: 'l',
            displayName: 'L',
            avatarUrl: null,
          },
        },
      } as any;
      presenceService.addConnection.mockResolvedValue(true);
      presenceService.updateStatus.mockResolvedValue({
        changed: true,
        status: 'online',
      });
      presenceService.presenceAudienceRooms.mockResolvedValue([]);

      await gateway.handleMessage(mockClient);

      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
      expect(websocketService.sendToAll).not.toHaveBeenCalled();
    });

    it('should call setConnectionIdle with true when idle flag is true', async () => {
      const mockClient = {
        id: 'socket-idle',
        handshake: {
          user: {
            id: 'user-idle',
            username: 'idleuser',
            displayName: 'Idle User',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.addConnection.mockResolvedValue(false);

      await gateway.handleMessage(mockClient, { idle: true });

      expect(presenceService.setConnectionIdle).toHaveBeenCalledWith(
        'user-idle',
        'socket-idle',
        true,
      );
    });

    it('should call setConnectionIdle with false when idle flag is false', async () => {
      const mockClient = {
        id: 'socket-active',
        handshake: {
          user: {
            id: 'user-active',
            username: 'activeuser',
            displayName: 'Active User',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.addConnection.mockResolvedValue(false);

      await gateway.handleMessage(mockClient, { idle: false });

      expect(presenceService.setConnectionIdle).toHaveBeenCalledWith(
        'user-active',
        'socket-active',
        false,
      );
    });

    it('should default idle to false when no data provided', async () => {
      const mockClient = {
        id: 'socket-nodata',
        handshake: {
          user: {
            id: 'user-nodata',
            username: 'nodatauser',
            displayName: 'No Data User',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.addConnection.mockResolvedValue(false);

      await gateway.handleMessage(mockClient);

      expect(presenceService.setConnectionIdle).toHaveBeenCalledWith(
        'user-nodata',
        'socket-nodata',
        false,
      );
    });

    it('skips the broadcast when the stored status no longer matches after the audience lookup', async () => {
      const mockClient = {
        id: 'socket-stale',
        handshake: {
          user: {
            id: 'user-stale',
            username: 'staleuser',
            displayName: 'Stale User',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.addConnection.mockResolvedValue(false);
      presenceService.updateStatus.mockResolvedValue({
        changed: true,
        status: 'idle',
      });
      presenceService.presenceAudienceRooms.mockResolvedValue(['community:c1']);
      // A newer handler already wrote online while this one awaited the DB.
      presenceService.currentStatus.mockResolvedValue('online');

      await gateway.handleMessage(mockClient, { idle: true });

      expect(presenceService.currentStatus).toHaveBeenCalledWith('user-stale');
      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
    });

    it('records last activity on each heartbeat', async () => {
      const mockClient = {
        id: 'socket-heartbeat',
        handshake: { user: { id: 'user-heartbeat' } },
      } as any;

      presenceService.addConnection.mockResolvedValue(false);

      await gateway.handleMessage(mockClient);

      expect(presenceService.touchLastActive).toHaveBeenCalledWith(
        'user-heartbeat',
      );
    });
  });

  describe('handleDisconnect', () => {
    it('removes the connection and broadcasts userOffline with status offline on the last connection', async () => {
      const mockClient = {
        id: 'socket-789',
        handshake: {
          user: {
            id: 'user-789',
            username: 'disconnectuser',
            displayName: 'Disconnect User',
            avatarUrl: 'https://example.com/avatar2.jpg',
          },
        },
      } as any;

      presenceService.removeConnection.mockResolvedValue(true);
      presenceService.presenceAudienceRooms.mockResolvedValue(['community:c1']);

      await gateway.handleDisconnect(mockClient);

      expect(presenceService.removeConnection).toHaveBeenCalledWith(
        'user-789',
        'socket-789',
      );
      expect(presenceService.updateStatus).not.toHaveBeenCalled();
      expect(websocketService.sendToAll).not.toHaveBeenCalled();
      expect(websocketService.sendToRooms).toHaveBeenCalledWith(
        ['community:c1'],
        ServerEvents.USER_OFFLINE,
        {
          userId: 'user-789',
          username: 'disconnectuser',
          displayName: 'Disconnect User',
          avatarUrl: 'https://example.com/avatar2.jpg',
          status: 'offline',
        },
      );
    });

    it('broadcasts userOnline idle when the last active device disconnects and only idle ones remain', async () => {
      const mockClient = {
        id: 'socket-999',
        handshake: {
          user: {
            id: 'user-999',
            username: 'activeuser',
            displayName: 'Active User',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.removeConnection.mockResolvedValue(false);
      presenceService.updateStatus.mockResolvedValue({
        changed: true,
        status: 'idle',
      });
      presenceService.presenceAudienceRooms.mockResolvedValue(['community:c1']);
      presenceService.currentStatus.mockResolvedValue('idle');

      await gateway.handleDisconnect(mockClient);

      expect(presenceService.removeConnection).toHaveBeenCalledWith(
        'user-999',
        'socket-999',
      );
      expect(presenceService.updateStatus).toHaveBeenCalledWith('user-999');
      expect(presenceService.touchLastActive).not.toHaveBeenCalled();
      expect(websocketService.sendToRooms).toHaveBeenCalledWith(
        ['community:c1'],
        ServerEvents.USER_ONLINE,
        expect.objectContaining({ userId: 'user-999', status: 'idle' }),
      );
    });

    it('does not broadcast when a non-last disconnect leaves the status unchanged', async () => {
      const mockClient = {
        id: 'socket-999',
        handshake: {
          user: {
            id: 'user-999',
            username: 'activeuser',
            displayName: 'Active User',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.removeConnection.mockResolvedValue(false);
      presenceService.updateStatus.mockResolvedValue({
        changed: false,
        status: 'online',
      });

      await gateway.handleDisconnect(mockClient);

      expect(websocketService.sendToAll).not.toHaveBeenCalled();
      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
      expect(presenceService.touchLastActive).not.toHaveBeenCalled();
    });

    it('skips the broadcast when the stored status changed before the audience lookup resolved', async () => {
      const mockClient = {
        id: 'socket-stale-disconnect',
        handshake: {
          user: {
            id: 'user-stale-disconnect',
            username: 'stale',
            displayName: 'Stale',
            avatarUrl: null,
          },
        },
      } as any;

      presenceService.removeConnection.mockResolvedValue(false);
      presenceService.updateStatus.mockResolvedValue({
        changed: true,
        status: 'idle',
      });
      presenceService.presenceAudienceRooms.mockResolvedValue(['community:c1']);
      presenceService.currentStatus.mockResolvedValue('online');

      await gateway.handleDisconnect(mockClient);

      expect(presenceService.currentStatus).toHaveBeenCalledWith(
        'user-stale-disconnect',
      );
      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
    });

    it('forces a last-activity write when the last connection goes', async () => {
      const mockClient = {
        id: 'socket-last',
        handshake: { user: { id: 'user-last' } },
      } as any;

      presenceService.removeConnection.mockResolvedValue(true);
      presenceService.presenceAudienceRooms.mockResolvedValue([]);

      await gateway.handleDisconnect(mockClient);

      expect(presenceService.touchLastActive).toHaveBeenCalledWith(
        'user-last',
        true,
      );
    });

    it('should handle disconnect without user in handshake', async () => {
      const mockClient = {
        id: 'socket-no-user',
        handshake: {},
      } as any;

      await gateway.handleDisconnect(mockClient);

      expect(presenceService.removeConnection).not.toHaveBeenCalled();
      expect(websocketService.sendToAll).not.toHaveBeenCalled();
    });

    it('should handle disconnect with partial user data', async () => {
      const mockClient = {
        id: 'socket-partial',
        handshake: {
          user: null,
        },
      } as any;

      await gateway.handleDisconnect(mockClient);

      expect(presenceService.removeConnection).not.toHaveBeenCalled();
      expect(websocketService.sendToAll).not.toHaveBeenCalled();
    });
  });
});
