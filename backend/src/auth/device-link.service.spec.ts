import type Redis from 'ioredis';
import { ConfigService } from '@nestjs/config';
import {
  HttpStatus,
  Logger,
  ServiceUnavailableException,
} from '@nestjs/common';
import { createFakeRedis } from '@/test-utils';
import type { InstanceService } from '@/instance/instance.service';
import type { OidcSettingsService } from '@/oidc/oidc-settings.service';
import { AuthAttemptLimiter } from './auth-attempt-limiter.service';
import type { AuthService } from './auth.service';
import { DeviceLinkController } from './device-link.controller';
import {
  DeviceLinkService,
  normalizeUserCode,
  USER_CODE_ALPHABET,
} from './device-link.service';
import { createHash } from 'crypto';
import { plainToInstance } from 'class-transformer';
import { validateSync } from 'class-validator';
import {
  ApproveDeviceLinkRequestDto,
  ClaimDeviceLinkRequestDto,
} from './dto/device-link.dto';

const owner = { sub: 'user-1', sid: 'session-1' };
const device = { clientType: 'web' as const, ipAddress: '203.0.113.7' };
const challenge = 'c'.repeat(43);

const instance = {
  getSettings: jest.fn(() => Promise.resolve({ deviceLinkSignIn: true })),
} as unknown as InstanceService;
const oidc = {
  publicAddress: jest.fn(() => Promise.resolve(null)),
} as unknown as OidcSettingsService;
const auth = {
  describeDevice: jest.fn(() => 'Browser'),
} as unknown as AuthService;

describe('normalizeUserCode', () => {
  it('ignores case, spaces and dashes', () => {
    expect(normalizeUserCode(' kxrt-wmpb ')).toBe('KXRTWMPB');
    expect(normalizeUserCode('KXRT WMPB')).toBe('KXRTWMPB');
  });

  it.each(['', 'KXRTWMP', 'KXRTWMPBB', 'KXRTWMPA', 'KXRTWMP1'])(
    'refuses %j',
    (typed) => {
      expect(normalizeUserCode(typed)).toBeNull();
    },
  );

  it('has twenty letters and no vowel', () => {
    expect(new Set(USER_CODE_ALPHABET).size).toBe(20);
    expect(USER_CODE_ALPHABET).not.toMatch(/[AEIOUY]/);
  });
});

describe('DeviceLinkService without Redis', () => {
  const down = () => Promise.reject(new Error('Connection is closed.'));
  const redis = {
    eval: jest.fn(down),
    get: jest.fn(down),
    pttl: jest.fn(down),
  };
  const limiter = {
    recordAttempt: jest.fn(() => Promise.resolve(0)),
    undoAttempt: jest.fn(),
  } as unknown as AuthAttemptLimiter;
  const service = new DeviceLinkService(
    redis as unknown as Redis,
    instance,
    oidc,
    auth,
    limiter,
  );

  beforeEach(() => jest.spyOn(Logger.prototype, 'error').mockImplementation());
  afterEach(() => jest.restoreAllMocks());

  // ioredis errors carry the failed command and its arguments
  it('logs only the message of a Redis error', async () => {
    redis.eval.mockRejectedValueOnce(
      Object.assign(new Error('READONLY'), {
        command: { name: 'eval', args: ['the-grant-code', '123456'] },
      }),
    );

    await expect(service.approve('id', owner)).rejects.toBeInstanceOf(
      ServiceUnavailableException,
    );

    expect((Logger.prototype.error as jest.Mock).mock.calls).toEqual([
      ['Code sign-in failed in Redis: READONLY'],
    ]);
  });

  it.each([
    ['start', () => service.start(owner)],
    ['claim', () => service.claim({ secret: 's' }, challenge, device)],
    ['status', () => service.status('id', owner)],
    ['approve', () => service.approve('id', owner)],
    ['refuse', () => service.refuse('id', owner)],
    ['poll', () => service.poll('code', 'v'.repeat(43))],
  ] as [string, () => Promise<unknown>][])('refuses %s', async (_, call) => {
    await expect(call()).rejects.toBeInstanceOf(ServiceUnavailableException);
  });
});

describe('DeviceLinkService wrong guesses', () => {
  const counters = createFakeRedis();
  const limiter = new AuthAttemptLimiter(
    counters as unknown as Redis,
    { get: () => 'production' } as unknown as ConfigService,
  );
  const redis = { eval: jest.fn(() => Promise.resolve('expired')) };
  const service = new DeviceLinkService(
    redis as unknown as Redis,
    instance,
    oidc,
    auth,
    limiter,
  );

  it('are refused after ten typed codes, before looking anything up', async () => {
    const claim = () =>
      service.claim({ userCode: 'BBBBBBBB' }, challenge, device);
    for (let i = 0; i < 10; i++) {
      await expect(claim()).rejects.toMatchObject({
        status: HttpStatus.NOT_FOUND,
      });
    }
    await expect(claim()).rejects.toMatchObject({
      status: HttpStatus.TOO_MANY_REQUESTS,
    });
    expect(redis.eval).toHaveBeenCalledTimes(10);
    expect(counters.ttls.get('device-link-claim-fail:203.0.113.7')).toBe(900);
    // A QR code's secret can't be guessed: it is looked up all the same
    await expect(
      service.claim({ secret: 's'.repeat(43) }, challenge, device),
    ).rejects.toMatchObject({ status: HttpStatus.NOT_FOUND });
    expect(redis.eval).toHaveBeenCalledTimes(11);
  });
});

describe('DeviceLinkController limits', () => {
  const limit = (method: keyof DeviceLinkController, name: string) =>
    Reflect.getMetadata(
      `THROTTLER:LIMIT${name}`,

      DeviceLinkController.prototype[method] as object,
    ) as unknown;

  it('are those of the design', () => {
    expect([limit('start', 'short'), limit('start', 'long')]).toEqual([2, 10]);
    expect([limit('claim', 'short'), limit('claim', 'long')]).toEqual([4, 10]);
    expect([limit('poll', 'long'), limit('status', 'long')]).toEqual([
      120, 120,
    ]);
  });
});

describe('the notes of a code sign-in', () => {
  const failed = (type: new () => object, field: string, note: unknown) =>
    validateSync(plainToInstance(type, { [field]: note })).some(
      (error) => error.property === field,
    );

  it.each([
    [ApproveDeviceLinkRequestDto, 'approvalNote'],
    [ClaimDeviceLinkRequestDto, 'deviceNote'],
  ])('are optional base64url of at most 4096 (%p)', (type, field) => {
    for (const good of [undefined, null, 'a', 'Az09-_', 'a'.repeat(4096)]) {
      expect(failed(type, field, good)).toBe(false);
    }
    for (const bad of ['', 'a'.repeat(4097), 'a=', 'a b', 'a\n', 1, ['a']]) {
      expect(failed(type, field, bad)).toBe(true);
    }
  });

  it('are polled only with an approved grant', async () => {
    const verifier = 'v'.repeat(43);
    const grant = {
      linkId: 'link',
      approvalNote: 'note',
      codeChallenge: createHash('sha256').update(verifier).digest('base64url'),
    };
    let status = 'approved';
    const redis = {
      get: () => Promise.resolve(JSON.stringify({ ...grant, status })),
    } as unknown as Redis;
    const service = new DeviceLinkService(
      redis,
      instance,
      oidc,
      auth,
      {} as AuthAttemptLimiter,
    );
    const poll = () => service.poll('code', verifier);

    await expect(poll()).resolves.toEqual({
      status: 'approved',
      approvalNote: 'note',
    });
    status = 'claimed';
    await expect(poll()).resolves.toEqual({ status: 'waiting' });
    status = 'refused';
    await expect(poll()).resolves.toEqual({ status: 'refused' });
  });
});
