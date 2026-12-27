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
  const chain = {
    zadd: jest.fn(),
    zremrangebyscore: jest.fn(),
    zremrangebyrank: jest.fn(),
    expire: jest.fn(),
    exec: jest.fn(),
  };
  const redis = {
    zscore: jest.fn(),
    zrem: jest.fn(),
    del: jest.fn(),
    multi: jest.fn(),
  };
  const KEY = 'auth:signed-out-devices:u';
  const NOW = new Date('2027-01-01T00:00:00Z').getTime();
  const DAY = 24 * 60 * 60 * 1000;
  const hoursAgo = (hours: number) => new Date(NOW - hours * 60 * 60 * 1000);
  const hang = () => new Promise<never>(() => {});

  /** The account's live sessions, then the ones of the device. */
  const tokens = (sessions: number, ofDevice = 0) => {
    mockDatabase.refreshToken.count
      .mockResolvedValueOnce(sessions)
      .mockResolvedValueOnce(ofDevice);
  };

  beforeEach(async () => {
    jest.resetAllMocks();
    jest.useFakeTimers({ now: NOW });
    mockDatabase = createMockDatabase();
    redis.zscore.mockResolvedValue(null);
    for (const step of Object.values(chain)) step.mockReturnValue(chain);
    chain.exec.mockResolvedValue([]);
    redis.multi.mockReturnValue(chain);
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

  afterEach(() => {
    jest.useRealTimers();
  });

  it('counts the live sessions, and the sessions of this account on the device', async () => {
    tokens(1);
    await service.isNewDevice('u', 'd');
    expect(mockDatabase.refreshToken.count.mock.calls).toEqual([
      [
        {
          where: {
            userId: 'u',
            consumed: false,
            expiresAt: { gt: new Date(NOW) },
          },
        },
      ],
      [{ where: { userId: 'u', deviceId: 'd' } }],
    ]);
  });

  it('calls a device new without a session or memory of it', async () => {
    tokens(1);
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(true);
  });

  it('knows a device with a session', async () => {
    tokens(1, 1);
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(false);
  });

  it('knows a device that signed out in the last 180 days', async () => {
    tokens(1);
    redis.zscore.mockResolvedValue(String(NOW - 180 * DAY + 1000));
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(false);
    expect(redis.zscore).toHaveBeenCalledWith(KEY, 'd');
  });

  it('calls a device new that signed out longer ago', async () => {
    tokens(1);
    redis.zscore.mockResolvedValue(String(NOW - 180 * DAY - 1000));
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(true);
  });

  it('calls a device new when Redis fails', async () => {
    tokens(1);
    redis.zscore.mockRejectedValue(new Error('down'));
    await expect(service.isNewDevice('u', 'd')).resolves.toBe(true);
  });

  it('stops waiting for a Redis that does not answer', async () => {
    tokens(1);
    redis.zscore.mockImplementation(hang);
    redis.zrem.mockImplementation(hang);
    redis.del.mockImplementation(hang);
    chain.exec.mockImplementation(hang);
    const done = Promise.all([
      service.isNewDevice('u', 'd'),
      service.rememberDevice('u', 'd', hoursAgo(48)),
      service.forgetDevice('u', 'd'),
      service.forgetDevices('u'),
    ]);
    await jest.advanceTimersByTimeAsync(1000);
    await expect(done).resolves.toEqual([
      true,
      undefined,
      undefined,
      undefined,
    ]);
  }, 5000);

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
    jwtService.decode.mockReturnValue({ sid: 'new-session' });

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

  it('remembers a device for 180 days, the newest 50', async () => {
    await service.rememberDevice('u', 'd', hoursAgo(24));
    expect(chain.zadd).toHaveBeenCalledWith(KEY, NOW, 'd');
    expect(chain.zremrangebyscore).toHaveBeenCalledWith(
      KEY,
      '-inf',
      NOW - 180 * DAY,
    );
    expect(chain.zremrangebyrank).toHaveBeenCalledWith(KEY, 0, -51);
    expect(chain.expire).toHaveBeenCalledWith(KEY, 15_552_000);
    expect(chain.exec).toHaveBeenCalled();
  });

  it('does not remember a session younger than a day', async () => {
    await service.rememberDevice('u', 'd', hoursAgo(23.9));
    expect(redis.multi).not.toHaveBeenCalled();
  });

  it('forgets one device, or all of them', async () => {
    await service.forgetDevice('u', 'd');
    expect(redis.zrem).toHaveBeenCalledWith(KEY, 'd');
    await service.forgetDevices('u');
    expect(redis.del).toHaveBeenCalledWith(KEY);
  });

  it('does not throw when it cannot remember or forget', async () => {
    chain.exec.mockRejectedValue(new Error('down'));
    redis.zrem.mockRejectedValue(new Error('down'));
    redis.del.mockRejectedValue(new Error('down'));
    await expect(
      service.rememberDevice('u', 'd', hoursAgo(48)),
    ).resolves.toBeUndefined();
    await expect(service.forgetDevice('u', 'd')).resolves.toBeUndefined();
    await expect(service.forgetDevices('u')).resolves.toBeUndefined();
  });
});
