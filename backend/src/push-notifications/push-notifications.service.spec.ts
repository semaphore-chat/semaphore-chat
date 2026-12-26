import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import {
  BadRequestException,
  Logger,
  UnauthorizedException,
} from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { createHmac } from 'node:crypto';
import * as dns from 'node:dns';
import type { Agent } from 'node:https';
import { PushNotificationsService } from './push-notifications.service';
import { DatabaseService } from '@/database/database.service';
import { createMockDatabase } from '@/test-utils';
import * as webpush from 'web-push';
import * as publicAddress from '@/common/utils/public-address.util';
import {
  PUSH_PRIVATE_HOSTS,
  PushPrivateHosts,
  parsePushPrivateHosts,
} from './push-private-hosts';

// Mock web-push module
jest.mock('web-push', () => ({
  setVapidDetails: jest.fn(),
  sendNotification: jest.fn(),
  generateVAPIDKeys: jest.fn(),
}));

// Endpoint hosts resolve as public here; the rules are tested in
// public-address and e2e (test/security-users.e2e-spec.ts)
jest.mock('@/common/utils/public-address.util', () => ({
  ...jest.requireActual('@/common/utils/public-address.util'),
  isPublicUrl: jest.fn(() => Promise.resolve(true)),
  resolvesToPublicOrPrivateNetwork: jest.fn(() => Promise.resolve(true)),
}));

describe('PushNotificationsService', () => {
  let service: PushNotificationsService;
  let mockDatabase: ReturnType<typeof createMockDatabase>;
  let configService: Mocked<ConfigService>;

  const mockVapidPublicKey = 'BNxFj3IxG...testPublicKey';
  const mockVapidPrivateKey = 'testPrivateKey123';

  beforeEach(async () => {
    mockDatabase = createMockDatabase();

    const { unit, unitRef } = await TestBed.solitary(PushNotificationsService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .mock<PushPrivateHosts>(PUSH_PRIVATE_HOSTS)
      .final(new PushPrivateHosts())
      .compile();

    service = unit;
    configService = unitRef.get(ConfigService);

    // Default: no env vars set (so DB/auto-gen paths are tested by default)
    configService.get.mockReturnValue(undefined);

    // Default: no settings in DB
    mockDatabase.instanceSettings.findFirst.mockResolvedValue(null);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('onModuleInit', () => {
    it('should use env vars when both VAPID keys are present (tier 1)', async () => {
      configService.get.mockImplementation((key: string) => {
        switch (key) {
          case 'VAPID_PUBLIC_KEY':
            return mockVapidPublicKey;
          case 'VAPID_PRIVATE_KEY':
            return mockVapidPrivateKey;
          case 'VAPID_SUBJECT':
            return 'mailto:test@example.com';
          default:
            return undefined;
        }
      });

      await service.onModuleInit();

      expect(webpush.setVapidDetails).toHaveBeenCalledWith(
        'mailto:test@example.com',
        mockVapidPublicKey,
        mockVapidPrivateKey,
      );
      expect(service.isEnabled()).toBe(true);
      expect(mockDatabase.instanceSettings.create).not.toHaveBeenCalled();
    });

    describe('the VAPID contact at startup', () => {
      const env = (values: Record<string, string>) =>
        configService.get.mockImplementation((key: string) => values[key]);
      const envKeys = {
        VAPID_PUBLIC_KEY: mockVapidPublicKey,
        VAPID_PRIVATE_KEY: mockVapidPrivateKey,
      };
      const generated = { publicKey: 'new-public', privateKey: 'new-private' };
      const savedAddress = (publicUrl: string) =>
        mockDatabase.oidcSettings.findUnique.mockResolvedValue({ publicUrl });

      beforeEach(() => {
        (webpush.generateVAPIDKeys as jest.Mock).mockReturnValue(generated);
      });

      it('uses the public address on a fresh install, and saves only the keys', async () => {
        savedAddress('https://chat.example.com/app');

        await service.onModuleInit();

        expect(webpush.setVapidDetails).toHaveBeenCalledWith(
          'https://chat.example.com',
          'new-public',
          'new-private',
        );
        expect(mockDatabase.instanceSettings.create).toHaveBeenCalledWith({
          data: {
            vapidPublicKey: 'new-public',
            vapidPrivateKey: 'new-private',
          },
        });
      });

      it('saves an explicit VAPID_SUBJECT with new keys', async () => {
        env({ VAPID_SUBJECT: 'mailto:me@example.com' });

        await service.onModuleInit();

        expect(mockDatabase.instanceSettings.create).toHaveBeenCalledWith({
          data: {
            vapidPublicKey: 'new-public',
            vapidPrivateKey: 'new-private',
            vapidSubject: 'mailto:me@example.com',
          },
        });
      });

      it('uses the public address in the replica that loses the key race', async () => {
        env({ PUBLIC_APP_URL: 'https://chat.example.com' });
        mockDatabase.instanceSettings.findFirst
          .mockResolvedValueOnce({ id: 'settings-1' })
          .mockResolvedValueOnce({
            id: 'settings-1',
            vapidPublicKey: 'winner-public',
            vapidPrivateKey: 'winner-private',
            vapidSubject: null,
          });
        mockDatabase.instanceSettings.updateMany.mockResolvedValue({
          count: 0,
        });

        await service.onModuleInit();

        expect(webpush.setVapidDetails).toHaveBeenCalledTimes(1);
        expect(webpush.setVapidDetails).toHaveBeenCalledWith(
          'https://chat.example.com',
          'winner-public',
          'winner-private',
        );
      });

      it('still starts with env keys when the database fails', async () => {
        env({ ...envKeys, PUBLIC_APP_URL: 'https://chat.example.com' });
        mockDatabase.instanceSettings.findFirst.mockRejectedValue(
          new Error('down'),
        );
        mockDatabase.oidcSettings.findUnique.mockRejectedValue(
          new Error('down'),
        );

        await service.onModuleInit();

        expect(service.isEnabled()).toBe(true);
        expect(webpush.setVapidDetails).toHaveBeenCalledWith(
          'https://chat.example.com',
          mockVapidPublicKey,
          mockVapidPrivateKey,
        );
      });

      it('uses the saved contact with env keys, over the public address', async () => {
        env({ ...envKeys, PUBLIC_APP_URL: 'https://chat.example.com' });
        mockDatabase.instanceSettings.findFirst.mockResolvedValue({
          id: 'settings-1',
          vapidSubject: 'mailto:db@example.com',
        });

        await service.onModuleInit();

        expect(webpush.setVapidDetails).toHaveBeenCalledWith(
          'mailto:db@example.com',
          mockVapidPublicKey,
          mockVapidPrivateKey,
        );
      });

      it('derives the contact again over a stored localhost default, saving nothing', async () => {
        mockDatabase.instanceSettings.findFirst.mockResolvedValue({
          id: 'settings-1',
          vapidPublicKey: 'db-public',
          vapidPrivateKey: 'db-private',
          vapidSubject: 'mailto:admin@localhost',
        });
        savedAddress('https://chat.example.com');

        await service.onModuleInit();

        expect(webpush.setVapidDetails).toHaveBeenCalledWith(
          'https://chat.example.com',
          'db-public',
          'db-private',
        );
        expect(mockDatabase.instanceSettings.updateMany).not.toHaveBeenCalled();
      });
    });

    it('keeps a stored non-default subject over PUBLIC_APP_URL', async () => {
      configService.get.mockImplementation((key: string) =>
        key === 'PUBLIC_APP_URL' ? 'https://chat.example.com' : undefined,
      );
      mockDatabase.instanceSettings.findFirst.mockResolvedValue({
        id: 'settings-1',
        vapidPublicKey: 'db-public',
        vapidPrivateKey: 'db-private',
        vapidSubject: 'mailto:db@example.com',
      });

      await service.onModuleInit();

      expect(webpush.setVapidDetails).toHaveBeenCalledWith(
        'mailto:db@example.com',
        'db-public',
        'db-private',
      );
      expect(mockDatabase.instanceSettings.updateMany).not.toHaveBeenCalled();
    });

    it('warns once with VAPID_SUBJECT named when the default is used', async () => {
      const warn = jest
        .spyOn(Logger.prototype, 'warn')
        .mockImplementation(() => undefined);
      configService.get.mockImplementation((key: string) => {
        if (key === 'VAPID_PUBLIC_KEY') return mockVapidPublicKey;
        if (key === 'VAPID_PRIVATE_KEY') return mockVapidPrivateKey;
        if (key === 'PUBLIC_APP_URL') return 'http://chat.example.com';
        return undefined;
      });

      await service.onModuleInit();

      expect(webpush.setVapidDetails).toHaveBeenCalledWith(
        'mailto:admin@localhost',
        mockVapidPublicKey,
        mockVapidPrivateKey,
      );
      const warnings = warn.mock.calls
        .map(([message]) => String(message))
        .filter((message) => message.includes('VAPID_SUBJECT'));
      expect(warnings).toHaveLength(1);
      warn.mockRestore();
    });

    it('should use default subject when env var not set (tier 1)', async () => {
      configService.get.mockImplementation((key: string) => {
        if (key === 'VAPID_PUBLIC_KEY') return mockVapidPublicKey;
        if (key === 'VAPID_PRIVATE_KEY') return mockVapidPrivateKey;
        return undefined;
      });

      await service.onModuleInit();

      expect(webpush.setVapidDetails).toHaveBeenCalledWith(
        'mailto:admin@localhost',
        mockVapidPublicKey,
        mockVapidPrivateKey,
      );
    });

    it('should load keys from database when env vars are absent (tier 2)', async () => {
      const dbPublicKey = 'db-public-key';
      const dbPrivateKey = 'db-private-key';

      mockDatabase.instanceSettings.findFirst.mockResolvedValue({
        id: 'settings-1',
        vapidPublicKey: dbPublicKey,
        vapidPrivateKey: dbPrivateKey,
        vapidSubject: 'mailto:db@example.com',
      });

      await service.onModuleInit();

      expect(webpush.setVapidDetails).toHaveBeenCalledWith(
        'mailto:db@example.com',
        dbPublicKey,
        dbPrivateKey,
      );
      expect(service.isEnabled()).toBe(true);
      expect(webpush.generateVAPIDKeys).not.toHaveBeenCalled();
    });

    it('should prefer env VAPID_SUBJECT over DB subject (tier 2)', async () => {
      configService.get.mockImplementation((key: string) => {
        if (key === 'VAPID_SUBJECT') return 'mailto:env@example.com';
        return undefined;
      });

      mockDatabase.instanceSettings.findFirst.mockResolvedValue({
        id: 'settings-1',
        vapidPublicKey: 'db-public',
        vapidPrivateKey: 'db-private',
        vapidSubject: 'mailto:db@example.com',
      });

      await service.onModuleInit();

      expect(webpush.setVapidDetails).toHaveBeenCalledWith(
        'mailto:env@example.com',
        'db-public',
        'db-private',
      );
    });

    it('should auto-generate keys when neither env vars nor DB keys exist (tier 3)', async () => {
      const generatedKeys = {
        publicKey: 'generated-public-key',
        privateKey: 'generated-private-key',
      };
      (webpush.generateVAPIDKeys as jest.Mock).mockReturnValue(generatedKeys);
      mockDatabase.instanceSettings.create.mockResolvedValue({
        id: 'settings-1',
      });

      await service.onModuleInit();

      expect(webpush.generateVAPIDKeys).toHaveBeenCalled();
      expect(webpush.setVapidDetails).toHaveBeenCalledWith(
        'mailto:admin@localhost',
        generatedKeys.publicKey,
        generatedKeys.privateKey,
      );
      expect(service.isEnabled()).toBe(true);
    });

    it('should persist auto-generated keys to new settings record', async () => {
      const generatedKeys = {
        publicKey: 'generated-public-key',
        privateKey: 'generated-private-key',
      };
      (webpush.generateVAPIDKeys as jest.Mock).mockReturnValue(generatedKeys);
      mockDatabase.instanceSettings.create.mockResolvedValue({
        id: 'settings-1',
      });

      await service.onModuleInit();

      expect(mockDatabase.instanceSettings.create).toHaveBeenCalledWith({
        data: {
          vapidPublicKey: generatedKeys.publicKey,
          vapidPrivateKey: generatedKeys.privateKey,
        },
      });
    });

    it('should conditionally update existing settings when auto-generating keys', async () => {
      mockDatabase.instanceSettings.findFirst.mockResolvedValue({
        id: 'settings-1',
        vapidPublicKey: null,
        vapidPrivateKey: null,
        vapidSubject: null,
      });

      const generatedKeys = {
        publicKey: 'generated-public-key',
        privateKey: 'generated-private-key',
      };
      (webpush.generateVAPIDKeys as jest.Mock).mockReturnValue(generatedKeys);
      mockDatabase.instanceSettings.updateMany.mockResolvedValue({
        count: 1,
      });

      await service.onModuleInit();

      expect(mockDatabase.instanceSettings.updateMany).toHaveBeenCalledWith({
        where: {
          id: 'settings-1',
          OR: [{ vapidPublicKey: null }, { vapidPublicKey: '' }],
        },
        data: {
          vapidPublicKey: generatedKeys.publicKey,
          vapidPrivateKey: generatedKeys.privateKey,
        },
      });
    });

    it('should auto-generate keys when DB has empty string VAPID fields (tier 3)', async () => {
      mockDatabase.instanceSettings.findFirst.mockResolvedValue({
        id: 'settings-1',
        vapidPublicKey: '',
        vapidPrivateKey: '',
        vapidSubject: '',
      });

      const generatedKeys = {
        publicKey: 'generated-public-key',
        privateKey: 'generated-private-key',
      };
      (webpush.generateVAPIDKeys as jest.Mock).mockReturnValue(generatedKeys);
      mockDatabase.instanceSettings.updateMany.mockResolvedValue({ count: 1 });

      await service.onModuleInit();

      expect(webpush.generateVAPIDKeys).toHaveBeenCalled();
      expect(mockDatabase.instanceSettings.updateMany).toHaveBeenCalledWith({
        where: {
          id: 'settings-1',
          OR: [{ vapidPublicKey: null }, { vapidPublicKey: '' }],
        },
        data: {
          vapidPublicKey: generatedKeys.publicKey,
          vapidPrivateKey: generatedKeys.privateKey,
        },
      });
      expect(service.isEnabled()).toBe(true);
    });

    it('should use existing keys when another instance wins the race', async () => {
      mockDatabase.instanceSettings.findFirst
        .mockResolvedValueOnce({
          id: 'settings-1',
          vapidPublicKey: null,
          vapidPrivateKey: null,
          vapidSubject: null,
        })
        // Second call (reload after race loss) returns the winner's keys
        .mockResolvedValueOnce({
          id: 'settings-1',
          vapidPublicKey: 'winner-public-key',
          vapidPrivateKey: 'winner-private-key',
          vapidSubject: 'mailto:winner@example.com',
        });

      const generatedKeys = {
        publicKey: 'loser-public-key',
        privateKey: 'loser-private-key',
      };
      (webpush.generateVAPIDKeys as jest.Mock).mockReturnValue(generatedKeys);
      // updateMany returns 0 — another instance already wrote keys
      mockDatabase.instanceSettings.updateMany.mockResolvedValue({ count: 0 });

      await service.onModuleInit();

      expect(webpush.setVapidDetails).toHaveBeenCalledWith(
        'mailto:winner@example.com',
        'winner-public-key',
        'winner-private-key',
      );
      expect(service.getVapidPublicKey()).toBe('winner-public-key');
    });

    it('should handle database errors gracefully', async () => {
      mockDatabase.instanceSettings.findFirst.mockRejectedValue(
        new Error('DB connection failed'),
      );

      await service.onModuleInit();

      expect(service.isEnabled()).toBe(false);
    });
  });

  describe('getVapidPublicKey', () => {
    it('should return cached public key when configured via env vars', async () => {
      configService.get.mockImplementation((key: string) => {
        if (key === 'VAPID_PUBLIC_KEY') return mockVapidPublicKey;
        if (key === 'VAPID_PRIVATE_KEY') return mockVapidPrivateKey;
        return undefined;
      });

      await service.onModuleInit();

      expect(service.getVapidPublicKey()).toBe(mockVapidPublicKey);
    });

    it('should return cached public key when loaded from DB', async () => {
      mockDatabase.instanceSettings.findFirst.mockResolvedValue({
        id: 'settings-1',
        vapidPublicKey: 'db-public-key',
        vapidPrivateKey: 'db-private-key',
        vapidSubject: null,
      });

      await service.onModuleInit();

      expect(service.getVapidPublicKey()).toBe('db-public-key');
    });

    it('should return null when not configured', async () => {
      mockDatabase.instanceSettings.findFirst.mockRejectedValue(
        new Error('DB error'),
      );

      await service.onModuleInit();

      expect(service.getVapidPublicKey()).toBeNull();
    });
  });

  describe('subscribe', () => {
    const userId = 'user-123';
    const subscribeDto = {
      endpoint: 'https://push.example.com/abc123',
      keys: {
        p256dh: 'testP256dhKey',
        auth: 'testAuthKey',
      },
      userAgent: 'Mozilla/5.0 Test',
    };

    beforeEach(() => {
      // The user row lock, and the session's token lock (any row will do)
      mockDatabase.$queryRaw.mockReset();
      mockDatabase.$queryRaw.mockResolvedValue([{ banned: false }]);
    });

    it('stores the session the subscription belongs to', async () => {
      await service.subscribe(userId, subscribeDto, 'session-1');

      // User first, then the session's token (lock order)
      const [userLock, tokenLock] = mockDatabase.$queryRaw.mock.calls;
      expect((userLock[0] as string[]).join('?')).toMatch(/"User".*FOR SHARE/s);
      expect((tokenLock[0] as string[]).join('?')).toMatch(
        /"RefreshToken"[\s\S]*LIMIT 1 FOR SHARE/,
      );
      expect(tokenLock.slice(1)).toEqual([userId, 'session-1']);
      const [{ create, update }] =
        mockDatabase.pushSubscription.upsert.mock.calls[0];
      expect(create.sessionId).toBe('session-1');
      expect(update.sessionId).toBe('session-1');
    });

    it('refuses a subscription for a session that has ended', async () => {
      mockDatabase.$queryRaw
        .mockResolvedValueOnce([{ banned: false }])
        .mockResolvedValue([]);

      await expect(
        service.subscribe(userId, subscribeDto, 'session-1'),
      ).rejects.toThrow(UnauthorizedException);
      expect(mockDatabase.pushSubscription.upsert).not.toHaveBeenCalled();
    });

    it("looks again when the token it locked was deleted but the session's successor wasn't visible yet", async () => {
      mockDatabase.$queryRaw
        .mockResolvedValueOnce([{ banned: false }])
        .mockResolvedValueOnce([])
        .mockResolvedValueOnce([{}]);

      await service.subscribe(userId, subscribeDto, 'session-1');

      expect(mockDatabase.pushSubscription.upsert).toHaveBeenCalled();
    });

    it.each([
      ['a banned user', [{ banned: true }]],
      ['a user that no longer exists', []],
    ])('refuses a subscription for %s', async (_name, userRows) => {
      mockDatabase.$queryRaw.mockResolvedValueOnce(userRows);

      await expect(
        service.subscribe(userId, subscribeDto, 'session-1'),
      ).rejects.toThrow(UnauthorizedException);
      expect(mockDatabase.pushSubscription.upsert).not.toHaveBeenCalled();
    });

    it('should upsert subscription in database', async () => {
      const mockSubscription = {
        id: 'sub-1',
        userId,
        endpoint: subscribeDto.endpoint,
        keys: subscribeDto.keys,
        userAgent: subscribeDto.userAgent,
        createdAt: new Date(),
        updatedAt: new Date(),
      };

      mockDatabase.pushSubscription.upsert.mockResolvedValue(mockSubscription);

      const result = await service.subscribe(userId, subscribeDto);

      expect(result).toEqual(mockSubscription);
      expect(mockDatabase.pushSubscription.upsert).toHaveBeenCalledWith({
        where: { endpoint: subscribeDto.endpoint },
        update: {
          userId,
          keys: subscribeDto.keys,
          userAgent: subscribeDto.userAgent,
          sessionId: null,
          updatedAt: expect.any(Date),
        },
        create: {
          userId,
          endpoint: subscribeDto.endpoint,
          keys: subscribeDto.keys,
          userAgent: subscribeDto.userAgent,
          sessionId: null,
        },
      });
    });

    it('should refuse a new subscription once the user has 10 others', async () => {
      mockDatabase.pushSubscription.count.mockResolvedValue(10);

      await expect(service.subscribe(userId, subscribeDto)).rejects.toThrow(
        BadRequestException,
      );
      expect(mockDatabase.pushSubscription.count).toHaveBeenCalledWith({
        where: { userId, NOT: { endpoint: subscribeDto.endpoint } },
      });
      expect(mockDatabase.pushSubscription.upsert).not.toHaveBeenCalled();
    });

    it('should still allow re-subscribing an existing endpoint at the limit', async () => {
      const mockSubscription = {
        id: 'sub-1',
        userId,
        endpoint: subscribeDto.endpoint,
        keys: subscribeDto.keys,
        userAgent: subscribeDto.userAgent,
        createdAt: new Date(),
        updatedAt: new Date(),
      };
      mockDatabase.pushSubscription.count.mockResolvedValue(9);
      mockDatabase.pushSubscription.upsert.mockResolvedValue(mockSubscription);

      await expect(service.subscribe(userId, subscribeDto)).resolves.toEqual(
        mockSubscription,
      );
    });
  });

  describe('subscribe: endpoint rules and PUSH_PRIVATE_HOSTS', () => {
    const keys = { p256dh: 'p', auth: 'a' };
    const isPublicUrl = publicAddress.isPublicUrl as jest.Mock;
    const resolvesPrivate =
      publicAddress.resolvesToPublicOrPrivateNetwork as jest.Mock;

    const withHosts = (raw: string) =>
      new PushNotificationsService(
        configService as unknown as ConfigService,
        mockDatabase as unknown as DatabaseService,
        parsePushPrivateHosts(raw).hosts,
      );

    beforeEach(() => {
      mockDatabase.pushSubscription.count.mockResolvedValue(0);
      mockDatabase.pushSubscription.upsert.mockResolvedValue({});
      mockDatabase.$queryRaw.mockResolvedValue([{ banned: false }]);
    });

    it('checks an unlisted host with the public-only rule', async () => {
      await withHosts('ntfy.lan').subscribe('u', {
        endpoint: 'https://ntfy.sh/upAbc?up=1',
        keys,
      });

      expect(isPublicUrl).toHaveBeenCalledWith('ntfy.sh');
      expect(resolvesPrivate).not.toHaveBeenCalled();
    });

    it('lets a listed host resolve to a private network', async () => {
      await withHosts('ntfy.lan').subscribe('u', {
        endpoint: 'https://NTFY.lan/upAbc?up=1',
        keys,
      });

      expect(resolvesPrivate).toHaveBeenCalledWith('ntfy.lan');
      expect(isPublicUrl).not.toHaveBeenCalled();
    });

    it('refuses a listed host whose addresses are not allowed', async () => {
      resolvesPrivate.mockResolvedValueOnce(false);

      await expect(
        withHosts('ntfy.lan').subscribe('u', {
          endpoint: 'https://ntfy.lan/up',
          keys,
        }),
      ).rejects.toThrow(BadRequestException);
      expect(mockDatabase.pushSubscription.upsert).not.toHaveBeenCalled();
    });

    it.each([
      ['a port no entry names', 'ntfy.lan:8443', 'https://ntfy.lan:9000/up'],
      [
        'a listed port on another host',
        'ntfy.lan:8443',
        'https://other.lan:8443/up',
      ],
      ['any non-default port without an entry', '', 'https://ntfy.sh:8443/up'],
    ])('refuses %s', async (_what, raw, endpoint) => {
      await expect(
        withHosts(raw).subscribe('u', { endpoint, keys }),
      ).rejects.toThrow(BadRequestException);
      expect(isPublicUrl).not.toHaveBeenCalled();
      expect(resolvesPrivate).not.toHaveBeenCalled();
    });

    it('accepts the port an entry names', async () => {
      await withHosts('ntfy.lan:8443').subscribe('u', {
        endpoint: 'https://ntfy.lan:8443/up',
        keys,
      });

      expect(resolvesPrivate).toHaveBeenCalledWith('ntfy.lan');
      expect(mockDatabase.pushSubscription.upsert).toHaveBeenCalled();
    });

    it('treats an explicit :443 as the default port', async () => {
      await withHosts('').subscribe('u', {
        endpoint: 'https://ntfy.sh:443/up',
        keys,
      });

      expect(isPublicUrl).toHaveBeenCalledWith('ntfy.sh');
    });

    it.each([
      [
        'a percent-encoded dot in the host',
        'https://127.0.0.1%2Eexample.com/up',
      ],
      ['a host containing braces', 'https://n{tfy}.lan/up'],
    ])('refuses %s', async (_what, endpoint) => {
      await expect(
        withHosts('').subscribe('u', { endpoint, keys }),
      ).rejects.toThrow(BadRequestException);
      expect(isPublicUrl).not.toHaveBeenCalled();
      expect(resolvesPrivate).not.toHaveBeenCalled();
    });
  });

  describe('unsubscribe', () => {
    it('should delete subscription from database', async () => {
      const userId = 'user-123';
      const endpoint = 'https://push.example.com/abc123';

      mockDatabase.pushSubscription.deleteMany.mockResolvedValue({ count: 1 });

      await service.unsubscribe(userId, endpoint);

      expect(mockDatabase.pushSubscription.deleteMany).toHaveBeenCalledWith({
        where: { userId, endpoint },
      });
    });
  });

  describe('sendToUser', () => {
    const userId = 'user-123';
    const payload = {
      title: 'Test Notification',
      body: 'Test body',
      tag: 'test-tag',
    };

    beforeEach(async () => {
      configService.get.mockImplementation((key: string) => {
        if (key === 'VAPID_PUBLIC_KEY') return mockVapidPublicKey;
        if (key === 'VAPID_PRIVATE_KEY') return mockVapidPrivateKey;
        return undefined;
      });
      await service.onModuleInit();
    });

    it('should return early when not configured', async () => {
      const unconfiguredService = new PushNotificationsService(
        configService as unknown as ConfigService,
        mockDatabase as unknown as DatabaseService,
        new PushPrivateHosts(),
      );
      // Don't call onModuleInit — service stays unconfigured

      const result = await unconfiguredService.sendToUser(userId, payload);

      expect(result).toEqual({ sent: 0, failed: 0 });
      expect(mockDatabase.pushSubscription.findMany).not.toHaveBeenCalled();
    });

    it('should return zeros when user has no subscriptions', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([]);

      const result = await service.sendToUser(userId, payload);

      expect(result).toEqual({ sent: 0, failed: 0 });
    });

    it('should send to all user subscriptions', async () => {
      const mockSubscriptions = [
        {
          id: 'sub-1',
          userId,
          endpoint: 'https://push1.example.com',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
        {
          id: 'sub-2',
          userId,
          endpoint: 'https://push2.example.com',
          keys: { p256dh: 'key2', auth: 'auth2' },
        },
      ];

      mockDatabase.pushSubscription.findMany.mockResolvedValue(
        mockSubscriptions,
      );
      (webpush.sendNotification as jest.Mock).mockResolvedValue({});

      const result = await service.sendToUser(userId, payload);

      expect(result).toEqual({ sent: 2, failed: 0 });
      expect(webpush.sendNotification).toHaveBeenCalledTimes(2);
    });

    it('sends only to subscriptions whose user agent starts with the given prefix', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-android',
          userId,
          endpoint: 'https://android.example.com',
          userAgent: 'Semaphore-Android/1.2.3 (Android 15)',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
        {
          id: 'sub-browser',
          userId,
          endpoint: 'https://browser.example.com',
          userAgent: 'Mozilla/5.0 (X11; Linux x86_64) Chrome/150.0.0.0',
          keys: { p256dh: 'key2', auth: 'auth2' },
        },
        {
          id: 'sub-no-user-agent',
          userId,
          endpoint: 'https://legacy.example.com',
          userAgent: null,
          keys: { p256dh: 'key3', auth: 'auth3' },
        },
      ]);
      (webpush.sendNotification as jest.Mock).mockResolvedValue({});

      const result = await service.sendToUser(userId, payload, {
        userAgentPrefix: 'Semaphore-Android/',
      });

      expect(result).toEqual({ sent: 1, failed: 0 });
      expect(webpush.sendNotification).toHaveBeenCalledTimes(1);
      expect(webpush.sendNotification).toHaveBeenCalledWith(
        expect.objectContaining({ endpoint: 'https://android.example.com' }),
        expect.anything(),
        expect.anything(),
      );
    });

    it('sends nothing when no subscription matches the user agent prefix', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-browser',
          userId,
          endpoint: 'https://browser.example.com',
          userAgent: 'Mozilla/5.0 (X11; Linux x86_64) Chrome/150.0.0.0',
          keys: { p256dh: 'key2', auth: 'auth2' },
        },
        {
          id: 'sub-no-user-agent',
          userId,
          endpoint: 'https://legacy.example.com',
          userAgent: null,
          keys: { p256dh: 'key3', auth: 'auth3' },
        },
      ]);

      const result = await service.sendToUser(userId, payload, {
        userAgentPrefix: 'Semaphore-Android/',
      });

      expect(result).toEqual({ sent: 0, failed: 0 });
      expect(webpush.sendNotification).not.toHaveBeenCalled();
    });

    it('sends to Android and browser subscriptions alike when no prefix is given', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-android',
          userId,
          endpoint: 'https://android.example.com',
          userAgent: 'Semaphore-Android/1.2.3 (Android 15)',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
        {
          id: 'sub-browser',
          userId,
          endpoint: 'https://browser.example.com',
          userAgent: 'Mozilla/5.0 (X11; Linux x86_64) Chrome/150.0.0.0',
          keys: { p256dh: 'key2', auth: 'auth2' },
        },
      ]);
      (webpush.sendNotification as jest.Mock).mockResolvedValue({});

      const result = await service.sendToUser(userId, payload);

      expect(result).toEqual({ sent: 2, failed: 0 });
      expect(webpush.sendNotification).toHaveBeenCalledTimes(2);
    });

    it('sends Apple push subscriptions the applePayload, the others the payload', async () => {
      const endpoints = [
        'https://web.push.apple.com/abc',
        'https://WEB.PUSH.APPLE.COM/def',
        'https://push.apple.com.example.org/ghi',
        'https://ntfy.sh/upAbc',
      ];
      mockDatabase.pushSubscription.findMany.mockResolvedValue(
        endpoints.map((endpoint, i) => ({
          id: `sub-${i}`,
          userId,
          endpoint,
          keys: { p256dh: 'key', auth: 'auth' },
        })),
      );
      (webpush.sendNotification as jest.Mock).mockResolvedValue({});

      await service.sendToUser(userId, payload, {
        applePayload: { title: 'For Apple', body: '' },
      });

      expect(
        (webpush.sendNotification as jest.Mock).mock.calls.map(
          ([, body]) => (JSON.parse(body as string) as { title: string }).title,
        ),
      ).toEqual(['For Apple', 'For Apple', payload.title, payload.title]);
    });

    it('counts refused, unreachable and expired sends apart, preferring a 403', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue(
        [500, 403, 429, undefined, 410, 404].map((_status, i) => ({
          id: `sub-${i}`,
          userId,
          endpoint: `https://fcm.googleapis.com/fcm/send/${i}`,
          keys: { p256dh: 'key', auth: 'auth' },
        })),
      );
      for (const statusCode of [500, 403, 429, undefined, 410, 404]) {
        (webpush.sendNotification as jest.Mock).mockRejectedValueOnce(
          statusCode ? { statusCode } : new Error('timeout'),
        );
      }

      await expect(service.sendToUser(userId, payload)).resolves.toEqual({
        sent: 0,
        failed: 6,
        pushServiceStatusCode: 403,
        unreachable: 1,
        expired: 2,
      });
    });

    it('reports the first refusal when none is a 403', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue(
        [500, 429].map((_status, i) => ({
          id: `sub-${i}`,
          userId,
          endpoint: `https://fcm.googleapis.com/fcm/send/${i}`,
          keys: { p256dh: 'key', auth: 'auth' },
        })),
      );
      (webpush.sendNotification as jest.Mock)
        .mockRejectedValueOnce({ statusCode: 500 })
        .mockRejectedValueOnce({ statusCode: 429 });

      const result = await service.sendToUser(userId, payload);

      expect(result.pushServiceStatusCode).toBe(500);
    });

    it('reports the status a push service refused with', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-apple',
          userId,
          endpoint: 'https://web.push.apple.com/abc',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
      ]);
      (webpush.sendNotification as jest.Mock).mockRejectedValue({
        statusCode: 403,
      });

      const result = await service.sendToUser(userId, payload);

      expect(result).toEqual({
        sent: 0,
        failed: 1,
        pushServiceStatusCode: 403,
      });
    });

    it('sends aes128gcm with normal urgency by default', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-1',
          userId,
          endpoint: 'https://push1.example.com/x',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
      ]);
      (webpush.sendNotification as jest.Mock).mockResolvedValue({});

      await service.sendToUser(userId, payload);

      expect(webpush.sendNotification).toHaveBeenCalledWith(
        {
          endpoint: 'https://push1.example.com/x',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
        JSON.stringify(payload),
        expect.objectContaining({
          contentEncoding: 'aes128gcm',
          urgency: 'normal',
          TTL: 86400,
          agent: expect.anything(),
        }),
      );
    });

    it('passes the urgency it is given', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-1',
          userId,
          endpoint: 'https://push1.example.com/x',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
      ]);
      (webpush.sendNotification as jest.Mock).mockResolvedValue({});

      await service.sendToUser(userId, payload, { urgency: 'high' });

      expect(webpush.sendNotification).toHaveBeenCalledWith(
        expect.anything(),
        expect.anything(),
        expect.objectContaining({ urgency: 'high' }),
      );
    });

    it('passes the TTL it is given', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-1',
          userId,
          endpoint: 'https://push1.example.com/x',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
      ]);
      (webpush.sendNotification as jest.Mock).mockResolvedValue({});

      await service.sendToUser(userId, payload, {
        urgency: 'high',
        ttlSeconds: 30,
      });

      expect(webpush.sendNotification).toHaveBeenCalledWith(
        expect.anything(),
        expect.anything(),
        expect.objectContaining({ urgency: 'high', TTL: 30 }),
      );
    });

    it('drops a stored subscription on a port that is no longer listed', async () => {
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-old',
          userId,
          endpoint: 'https://ntfy.lan:8443/up',
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
      ]);
      mockDatabase.pushSubscription.delete.mockResolvedValue({});

      const result = await service.sendToUser(userId, payload);

      expect(result).toEqual({ sent: 0, failed: 1, expired: 1 });
      expect(webpush.sendNotification).not.toHaveBeenCalled();
      expect(mockDatabase.pushSubscription.delete).toHaveBeenCalledWith({
        where: { id: 'sub-old' },
      });
    });

    it('should send in chunks of at most five at a time', async () => {
      const subscriptions = Array.from({ length: 12 }, (_, i) => ({
        id: `sub-${i}`,
        userId,
        endpoint: `https://push${i}.example.com`,
        keys: { p256dh: `key${i}`, auth: `auth${i}` },
      }));
      mockDatabase.pushSubscription.findMany.mockResolvedValue(subscriptions);

      let inFlight = 0;
      let maxInFlight = 0;
      (webpush.sendNotification as jest.Mock).mockImplementation(async () => {
        inFlight++;
        maxInFlight = Math.max(maxInFlight, inFlight);
        // An async mock runs to its first await synchronously, so calls the
        // service makes without waiting pile up here: maxInFlight is the
        // fan-out width.
        await Promise.resolve();
        inFlight--;
        return {};
      });

      const result = await service.sendToUser(userId, payload);

      expect(result).toEqual({ sent: 12, failed: 0 });
      expect(maxInFlight).toBe(5);
    });

    it('should remove expired subscriptions (410 status)', async () => {
      const mockSubscription = {
        id: 'sub-1',
        userId,
        endpoint: 'https://push.example.com',
        keys: { p256dh: 'key1', auth: 'auth1' },
      };

      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        mockSubscription,
      ]);
      (webpush.sendNotification as jest.Mock).mockRejectedValue({
        statusCode: 410,
      });
      mockDatabase.pushSubscription.delete.mockResolvedValue(mockSubscription);

      const result = await service.sendToUser(userId, payload);

      expect(result).toEqual({ sent: 0, failed: 1, expired: 1 });
      expect(mockDatabase.pushSubscription.delete).toHaveBeenCalledWith({
        where: { id: 'sub-1' },
      });
    });

    it('should remove not found subscriptions (404 status)', async () => {
      const mockSubscription = {
        id: 'sub-1',
        userId,
        endpoint: 'https://push.example.com',
        keys: { p256dh: 'key1', auth: 'auth1' },
      };

      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        mockSubscription,
      ]);
      (webpush.sendNotification as jest.Mock).mockRejectedValue({
        statusCode: 404,
      });
      mockDatabase.pushSubscription.delete.mockResolvedValue(mockSubscription);

      const result = await service.sendToUser(userId, payload);

      expect(result).toEqual({ sent: 0, failed: 1, expired: 1 });
      expect(mockDatabase.pushSubscription.delete).toHaveBeenCalledWith({
        where: { id: 'sub-1' },
      });
    });
  });

  describe('the agent a send uses', () => {
    const userId = 'user-123';
    const payload = { title: 'Test Notification', body: 'Test body' };

    /** Makes every name resolve through `table` (unknown names fail). */
    function fakeDns(table: Record<string, string>): void {
      jest.spyOn(dns, 'lookup').mockImplementation(((
        host: string,
        _options: unknown,
        callback: (
          error: NodeJS.ErrnoException | null,
          address: string,
          family: number,
        ) => void,
      ) => {
        const address = table[host];
        if (!address) {
          callback(
            Object.assign(new Error('ENOTFOUND'), { code: 'ENOTFOUND' }),
            '',
            0,
          );
          return;
        }
        callback(null, address, address.includes(':') ? 6 : 4);
      }) as never);
    }

    /** The agent handle web-push is given when it sends to `endpoint`. */
    async function agentFor(
      rawHosts: string,
      endpoint: string,
    ): Promise<Agent> {
      const pushService = new PushNotificationsService(
        configService as unknown as ConfigService,
        mockDatabase as unknown as DatabaseService,
        parsePushPrivateHosts(rawHosts).hosts,
      );
      configService.get.mockImplementation((key: string) => {
        if (key === 'VAPID_PUBLIC_KEY') return mockVapidPublicKey;
        if (key === 'VAPID_PRIVATE_KEY') return mockVapidPrivateKey;
        return undefined;
      });
      await pushService.onModuleInit();
      mockDatabase.pushSubscription.findMany.mockResolvedValue([
        {
          id: 'sub-1',
          userId,
          endpoint,
          keys: { p256dh: 'key1', auth: 'auth1' },
        },
      ]);
      (webpush.sendNotification as jest.Mock).mockResolvedValue({});

      await pushService.sendToUser(userId, payload);

      const calls = (webpush.sendNotification as jest.Mock).mock.calls;
      return calls[calls.length - 1][2].agent as Agent;
    }

    function lookupWith(
      agent: Agent,
      host: string,
    ): Promise<NodeJS.ErrnoException | null> {
      const lookup = agent.options.lookup;
      if (!lookup) throw new Error('the agent has no lookup');
      return new Promise((resolve) => {
        lookup(host, {}, (error) => resolve(error));
      });
    }

    afterEach(() => jest.restoreAllMocks());

    it('allows a listed host that resolves to a LAN address', async () => {
      fakeDns({ 'ntfy.lan': '192.168.1.5' });
      const agent = await agentFor('ntfy.lan', 'https://ntfy.lan/up');

      await expect(lookupWith(agent, 'ntfy.lan')).resolves.toBeNull();
    });

    it('refuses an unlisted host that resolves to a LAN address', async () => {
      fakeDns({ 'other.lan': '192.168.1.5' });
      const agent = await agentFor('ntfy.lan', 'https://other.lan/up');

      expect((await lookupWith(agent, 'other.lan'))?.code).toBe('ENOTFOUND');
    });

    it.each([
      ['loopback', '127.0.0.1'],
      ['the metadata service', '169.254.169.254'],
      ['an IPv4-mapped LAN address', '::ffff:192.168.1.5'],
    ])('refuses a listed host resolving to %s', async (_what, address) => {
      fakeDns({ 'ntfy.lan': address });
      const agent = await agentFor('ntfy.lan', 'https://ntfy.lan/up');

      expect((await lookupWith(agent, 'ntfy.lan'))?.code).toBe('ENOTFOUND');
    });

    it('refuses an IP literal at connection time, without a lookup', async () => {
      const agent = await agentFor('', 'https://ntfy.sh/up');

      expect(() =>
        agent.createConnection({ host: '127.0.0.1', port: 443 }),
      ).toThrow(/non-public/);
    });
  });

  describe('action tokens', () => {
    const jwtSecret = 'test-jwt-secret';
    const userId = 'user-123';
    const notificationId = 'notification-456';

    beforeEach(() => {
      configService.get.mockImplementation((key: string) => {
        if (key === 'JWT_SECRET') return jwtSecret;
        return undefined;
      });
    });

    describe('createActionToken', () => {
      it('should return null when JWT_SECRET is not configured', () => {
        configService.get.mockReturnValue(undefined);

        const token = service.createActionToken(userId, notificationId);

        expect(token).toBeNull();
      });

      it('should create a token with exactly two dot-separated parts', () => {
        const token = service.createActionToken(userId, notificationId);

        expect(token).not.toBeNull();
        expect(token!.split('.')).toHaveLength(2);
      });
    });

    describe('verifyActionToken', () => {
      it('should round-trip: verify returns the ids used to create the token', () => {
        const token = service.createActionToken(userId, notificationId);

        const claims = service.verifyActionToken(token!);

        expect(claims).toEqual({ userId, notificationId });
      });

      it('should return null when JWT_SECRET is not configured', () => {
        const token = service.createActionToken(userId, notificationId);

        configService.get.mockReturnValue(undefined);
        const claims = service.verifyActionToken(token!);

        expect(claims).toBeNull();
      });

      it('should reject a token with a tampered payload', () => {
        const token = service.createActionToken(userId, notificationId);
        const [, signature] = token!.split('.');

        const tamperedPayload = Buffer.from(
          JSON.stringify({
            u: 'attacker',
            n: notificationId,
            exp: Math.floor(Date.now() / 1000) + 1000,
          }),
        ).toString('base64url');

        const claims = service.verifyActionToken(
          `${tamperedPayload}.${signature}`,
        );

        expect(claims).toBeNull();
      });

      it('should reject a token with a tampered signature', () => {
        const token = service.createActionToken(userId, notificationId);
        const [payloadB64, signature] = token!.split('.');
        // Flip a character in the middle of the signature (not the last
        // char — in a 32-byte base64url digest the last char's low bits
        // are padding, so some substitutions there are no-ops).
        const mid = Math.floor(signature.length / 2);
        const tamperedChar = signature[mid] === 'A' ? 'B' : 'A';
        const tamperedSignature =
          signature.slice(0, mid) + tamperedChar + signature.slice(mid + 1);

        const claims = service.verifyActionToken(
          `${payloadB64}.${tamperedSignature}`,
        );

        expect(claims).toBeNull();
      });

      it('should reject a token with a truncated signature', () => {
        const token = service.createActionToken(userId, notificationId);
        const [payloadB64, signature] = token!.split('.');

        const claims = service.verifyActionToken(
          `${payloadB64}.${signature.slice(0, 4)}`,
        );

        expect(claims).toBeNull();
      });

      it.each(['', 'abc', 'a.b.c'])(
        'should reject malformed token %j',
        (malformed) => {
          const claims = service.verifyActionToken(malformed);

          expect(claims).toBeNull();
        },
      );

      it('should reject an expired token', () => {
        // Hand-craft a token using the same derivation as the service, but
        // with an already-expired `exp`.
        const key = createHmac('sha256', jwtSecret)
          .update('semaphore-push-action-v1')
          .digest();
        const payload = {
          u: userId,
          n: notificationId,
          exp: Math.floor(Date.now() / 1000) - 10,
        };
        const payloadB64 = Buffer.from(JSON.stringify(payload)).toString(
          'base64url',
        );
        const signature = createHmac('sha256', key)
          .update(payloadB64)
          .digest('base64url');
        const expiredToken = `${payloadB64}.${signature}`;

        const claims = service.verifyActionToken(expiredToken);

        expect(claims).toBeNull();
      });

      it('should reject a token whose payload is missing required fields', () => {
        const key = createHmac('sha256', jwtSecret)
          .update('semaphore-push-action-v1')
          .digest();
        const payload = { u: userId }; // missing n and exp
        const payloadB64 = Buffer.from(JSON.stringify(payload)).toString(
          'base64url',
        );
        const signature = createHmac('sha256', key)
          .update(payloadB64)
          .digest('base64url');

        const claims = service.verifyActionToken(`${payloadB64}.${signature}`);

        expect(claims).toBeNull();
      });

      it('should reject a token whose payload is unparseable JSON', () => {
        const key = createHmac('sha256', jwtSecret)
          .update('semaphore-push-action-v1')
          .digest();
        const payloadB64 = Buffer.from('not-json').toString('base64url');
        const signature = createHmac('sha256', key)
          .update(payloadB64)
          .digest('base64url');

        const claims = service.verifyActionToken(`${payloadB64}.${signature}`);

        expect(claims).toBeNull();
      });

      it('should reject a DM decline token (a different key)', () => {
        const token = service.createDmDeclineToken(userId, 'dm-1', 'call-1');

        expect(service.verifyActionToken(token!)).toBeNull();
      });
    });

    describe('DM decline tokens', () => {
      it('round-trips the user, the DM and the call', () => {
        const token = service.createDmDeclineToken(userId, 'dm-1', 'call-1');

        expect(service.verifyDmDeclineToken(token!)).toEqual({
          userId,
          dmGroupId: 'dm-1',
          callId: 'call-1',
        });
      });

      it('is null without JWT_SECRET', () => {
        configService.get.mockReturnValue(undefined);

        expect(
          service.createDmDeclineToken(userId, 'dm-1', 'call-1'),
        ).toBeNull();
      });

      it('expires after 60 seconds', () => {
        const now = Date.now();
        const spy = jest.spyOn(Date, 'now').mockReturnValue(now);
        const token = service.createDmDeclineToken(userId, 'dm-1', 'call-1');

        spy.mockReturnValue(now + 59_000);
        expect(service.verifyDmDeclineToken(token!)).not.toBeNull();
        spy.mockReturnValue(now + 61_000);
        expect(service.verifyDmDeclineToken(token!)).toBeNull();
        spy.mockRestore();
      });

      it('rejects a mark-read token (a different key)', () => {
        const token = service.createActionToken(userId, 'dm-1');

        expect(service.verifyDmDeclineToken(token!)).toBeNull();
      });

      it('rejects a tampered payload', () => {
        const token = service.createDmDeclineToken(userId, 'dm-1', 'call-1');
        const [, signature] = token!.split('.');
        const forged = Buffer.from(
          JSON.stringify({
            u: 'someone-else',
            g: 'dm-1',
            c: 'call-1',
            exp: Math.floor(Date.now() / 1000) + 60,
          }),
        ).toString('base64url');

        expect(
          service.verifyDmDeclineToken(`${forged}.${signature}`),
        ).toBeNull();
      });

      it('rejects a correctly signed token that lacks the call id', () => {
        const key = createHmac('sha256', jwtSecret)
          .update('semaphore-push-dm-decline-v1')
          .digest();
        const payloadB64 = Buffer.from(
          JSON.stringify({
            u: userId,
            g: 'dm-1',
            exp: Math.floor(Date.now() / 1000) + 60,
          }),
        ).toString('base64url');
        const signature = createHmac('sha256', key)
          .update(payloadB64)
          .digest('base64url');

        expect(
          service.verifyDmDeclineToken(`${payloadB64}.${signature}`),
        ).toBeNull();
      });

      it('rejects malformed tokens without throwing', () => {
        for (const bad of ['', 'a', 'a.b.c', '.', 'bm90LWpzb24.x']) {
          expect(service.verifyDmDeclineToken(bad)).toBeNull();
        }
      });
    });
  });

  describe('cleanupExpiredSubscriptions', () => {
    it('should delete subscriptions older than 30 days', async () => {
      mockDatabase.pushSubscription.deleteMany.mockResolvedValue({ count: 5 });

      const result = await service.cleanupExpiredSubscriptions();

      expect(result).toBe(5);
      expect(mockDatabase.pushSubscription.deleteMany).toHaveBeenCalledWith({
        where: {
          updatedAt: {
            lt: expect.any(Date),
          },
        },
      });

      // Verify the date is approximately 30 days ago
      const callArgs =
        mockDatabase.pushSubscription.deleteMany.mock.calls[0][0];
      const thirtyDaysAgo = new Date();
      thirtyDaysAgo.setDate(thirtyDaysAgo.getDate() - 30);
      const calledDate = callArgs.where.updatedAt.lt as Date;

      // Should be within a few seconds of 30 days ago
      expect(
        Math.abs(calledDate.getTime() - thirtyDaysAgo.getTime()),
      ).toBeLessThan(5000);
    });
  });
});
