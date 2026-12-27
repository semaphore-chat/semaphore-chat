import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { JwtService } from '@nestjs/jwt';
import { SignInNoticeService } from './sign-in-notice.service';
import { DatabaseService } from '@/database/database.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { createMockDatabase } from '@/test-utils';

describe('SignInNoticeService', () => {
  let service: SignInNoticeService;
  let mockDatabase: ReturnType<typeof createMockDatabase>;
  let jwtService: Mocked<JwtService>;
  let emitter: Mocked<EventEmitter2>;
  const redis = {
    sismember: jest.fn(),
    sadd: jest.fn(),
    expire: jest.fn(),
  };

  /** The account's live sessions, then the ones of the device. */
  const tokens = (sessions: number, ofDevice = 0) => {
    mockDatabase.refreshToken.count
      .mockResolvedValueOnce(sessions)
      .mockResolvedValueOnce(ofDevice);
  };

  beforeEach(async () => {
    jest.resetAllMocks();
    mockDatabase = createMockDatabase();
    redis.sismember.mockResolvedValue(0);
    const { unit, unitRef } = await TestBed.solitary(SignInNoticeService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .mock(REDIS_CLIENT)
      .final(redis)
      .compile();
    service = unit;
    jwtService = unitRef.get(JwtService);
    emitter = unitRef.get(EventEmitter2);
  });

  it('calls a device new without a session or memory of it', async () => {
    tokens(1);
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(true);
  });

  it('knows a device with a session', async () => {
    tokens(1, 1);
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(false);
  });

  it('knows a device that signed out', async () => {
    tokens(1);
    redis.sismember.mockResolvedValue(1);
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(false);
  });

  it('says nothing when there is no session to tell', async () => {
    tokens(0);
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(false);
  });

  it('takes a client without a device id for new', async () => {
    tokens(1);
    await expect(service.isNewDevice('u')).resolves.toBe(true);
  });

  it('does not throw when the lookup fails', async () => {
    mockDatabase.refreshToken.count.mockRejectedValue(new Error('down'));
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(false);
  });

  it('announces to every session but the new one', () => {
    jwtService.decode.mockReturnValue({ sid: 'new-session' } as never);

    service.announce('u', '203.0.113.5', 'token');

    expect(emitter.emit).toHaveBeenCalledWith(RoomEvents.AUTH_DESKTOP_SIGN_IN, {
      userId: 'u',
      ipAddress: '203.0.113.5',
      exceptSessionId: 'new-session',
    });
  });

  it('does not throw when announcing fails', () => {
    emitter.emit.mockImplementation(() => {
      throw new Error('down');
    });
    expect(() => service.announce('u', undefined, 'token')).not.toThrow();
  });

  it('remembers a device, and does not throw when it cannot', async () => {
    await service.rememberDevice('u', 'd');
    expect(redis.sadd).toHaveBeenCalledWith('auth:remembered-devices:u', 'd');
    expect(redis.expire).toHaveBeenCalled();

    redis.sadd.mockRejectedValue(new Error('down'));
    await expect(service.rememberDevice('u', 'd')).resolves.toBeUndefined();
  });
});
