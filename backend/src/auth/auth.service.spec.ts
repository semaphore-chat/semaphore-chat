import { TestBed } from '@suites/unit';
import {
  AuthAttemptLimiter,
  LOGIN_FAILURE_LIMIT,
  LOGIN_FAILURE_WINDOW_SECONDS,
  loginFailureGroup,
} from './auth-attempt-limiter.service';
import type Redis from 'ioredis';
import type { Mocked } from '@suites/doubles.jest';
import { AuthService, SESSION_ACTIVITY_DELAY_MS } from './auth.service';
import { SignInNoticeService } from './sign-in-notice.service';
import { UserService } from '../user/user.service';
import {
  JsonWebTokenError,
  JwtService,
  NotBeforeError,
  TokenExpiredError,
} from '@nestjs/jwt';
import { DatabaseService } from '@/database/database.service';
import { ConfigService } from '@nestjs/config';
import { UnauthorizedException } from '@nestjs/common';
import * as bcrypt from 'bcrypt';
import {
  UserFactory,
  RefreshTokenFactory,
  createMockDatabase,
  createMockJwtService,
  createMockConfigService,
  createFakeRedis,
} from '@/test-utils';
import { UserEntity } from '@/user/dto/user-response.dto';
import { SessionRevocationService } from './session-revocation.service';
import {
  REFRESH_TOKEN_REUSE_GRACE_MS,
  RefreshTokenGraceService,
} from './refresh-token-grace.service';

// Mock bcrypt — hashSync must return a value so the DUMMY_HASH class property initializes
jest.mock('bcrypt', () => ({
  ...jest.requireActual('bcrypt'),
  compare: jest.fn(),
  hash: jest.fn(),
  hashSync: jest.fn(() => '$2b$10$dummy-hash-for-timing-attack-prevention'),
}));

describe('AuthService', () => {
  let service: AuthService;
  let signInNotices: Mocked<SignInNoticeService>;
  let userService: Mocked<UserService>;
  let jwtService: Mocked<JwtService>;
  let sessionRevocationService: Mocked<SessionRevocationService>;
  let refreshTokenGraceService: Mocked<RefreshTokenGraceService>;
  let mockDatabase: ReturnType<typeof createMockDatabase>;

  const mockBcrypt = bcrypt as jest.Mocked<typeof bcrypt>;

  beforeEach(async () => {
    mockDatabase = createMockDatabase();
    const mockJwtService = createMockJwtService();

    const { unit, unitRef } = await TestBed.solitary(AuthService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .mock(JwtService)
      .final(mockJwtService)
      .mock(ConfigService)
      .final(
        createMockConfigService({
          JWT_REFRESH_SECRET: 'test-refresh-secret',
        }),
      )
      .compile();

    service = unit;
    signInNotices = unitRef.get(SignInNoticeService);
    userService = unitRef.get(UserService);
    sessionRevocationService = unitRef.get(SessionRevocationService);
    refreshTokenGraceService = unitRef.get(RefreshTokenGraceService);
    jwtService = mockJwtService as unknown as Mocked<JwtService>;
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('constructor', () => {
    it('should throw error if JWT_REFRESH_SECRET is not set', () => {
      expect(() => {
        new AuthService(
          userService as unknown as UserService,
          jwtService as unknown as JwtService,
          mockDatabase as unknown as DatabaseService,
          createMockConfigService({
            JWT_REFRESH_SECRET: undefined,
          }) as unknown as ConfigService,
          sessionRevocationService as unknown as SessionRevocationService,
          refreshTokenGraceService as unknown as RefreshTokenGraceService,
          {} as AuthAttemptLimiter,
          {} as SignInNoticeService,
        );
      }).toThrow('JWT_REFRESH_SECRET not set');
    });
  });

  describe('validateUser: failed sign-in limit per account and client', () => {
    // A real limiter on an in-memory Redis
    let redis: ReturnType<typeof createFakeRedis>;
    let limited: AuthService;
    const owner = UserFactory.build({ username: 'owner' });
    const ATTACKER = '198.51.100.9';
    const OWNER_IP = '203.0.113.5';

    beforeEach(() => {
      redis = createFakeRedis();
      limited = new AuthService(
        userService as unknown as UserService,
        jwtService as unknown as JwtService,
        mockDatabase as unknown as DatabaseService,
        createMockConfigService({
          JWT_REFRESH_SECRET: 'test-refresh-secret',
          NODE_ENV: 'production',
        }) as unknown as ConfigService,
        sessionRevocationService as unknown as SessionRevocationService,
        refreshTokenGraceService as unknown as RefreshTokenGraceService,
        new AuthAttemptLimiter(
          redis as unknown as Redis,
          createMockConfigService({
            NODE_ENV: 'production',
          }) as unknown as ConfigService,
        ),
        {} as SignInNoticeService,
      );
      jest.spyOn(userService, 'findByUsername').mockResolvedValue(owner);
      mockBcrypt.compare.mockImplementation(((pass: string) =>
        Promise.resolve(pass === 'right')) as never);
    });

    const failFrom = async (ip: string, times = LOGIN_FAILURE_LIMIT) => {
      for (let i = 0; i < times; i++) {
        expect(await limited.validateUser('owner', 'guess', ip)).toBeNull();
      }
    };

    it('refuses the 11th guess from the same client with 429, before checking the password', async () => {
      await failFrom(ATTACKER);
      mockBcrypt.compare.mockClear();

      await expect(
        limited.validateUser('Owner', 'right', ATTACKER),
      ).rejects.toMatchObject({ status: 429 });
      expect(bcrypt.compare).not.toHaveBeenCalled();
    });

    it('still lets another client sign in with the right password while one client is locked', async () => {
      await failFrom(ATTACKER);

      await expect(
        limited.validateUser('owner', 'right', OWNER_IP),
      ).resolves.toBeInstanceOf(UserEntity);
    });

    it('counts addresses of one IPv6 /64 as one client', async () => {
      await failFrom('2001:db8:1:2::1', LOGIN_FAILURE_LIMIT - 1);
      await failFrom('2001:db8:1:2::77', 1);

      await expect(
        limited.validateUser('owner', 'right', '2001:db8:1:2::abc'),
      ).rejects.toMatchObject({ status: 429 });
    });

    it('counts tries for 15 minutes from the first', async () => {
      const key = 'login-fail:owner:198.51.100.9';
      await failFrom(ATTACKER, 1);
      expect(redis.ttls.get(key)).toBe(15 * 60);

      await failFrom(ATTACKER, LOGIN_FAILURE_LIMIT - 1);
      await expect(
        limited.validateUser('owner', 'right', ATTACKER),
      ).rejects.toMatchObject({ status: 429 });
      expect(redis.ttls.get(key)).toBe(15 * 60);
    });

    it('does not count a try when the user cannot be looked up', async () => {
      jest
        .spyOn(userService, 'findByUsername')
        .mockRejectedValue(new Error('down'));
      for (let i = 0; i < LOGIN_FAILURE_LIMIT + 1; i++) {
        await expect(
          limited.validateUser('owner', 'right', ATTACKER),
        ).rejects.toThrow('down');
      }
      jest.spyOn(userService, 'findByUsername').mockResolvedValue(owner);
      await expect(
        limited.validateUser('owner', 'right', ATTACKER),
      ).resolves.toBeInstanceOf(UserEntity);
    });

    it('counts unknown usernames too (no enumeration)', async () => {
      jest.spyOn(userService, 'findByUsername').mockResolvedValue(null);
      for (let i = 0; i < LOGIN_FAILURE_LIMIT; i++) {
        expect(
          await limited.validateUser('Nobody', 'guess', ATTACKER),
        ).toBeNull();
      }
      await expect(
        limited.validateUser('nobody', 'guess', ATTACKER),
      ).rejects.toMatchObject({ status: 429 });
    });

    it('checks no more than the limit of tries sent at once', async () => {
      mockBcrypt.compare.mockClear();

      const results = await Promise.allSettled(
        Array.from({ length: LOGIN_FAILURE_LIMIT + 5 }, () =>
          limited.validateUser('owner', 'guess', ATTACKER),
        ),
      );

      expect(results.filter((r) => r.status === 'rejected')).toHaveLength(5);
      expect(bcrypt.compare).toHaveBeenCalledTimes(LOGIN_FAILURE_LIMIT);
    });

    it("clears the client's count on a successful sign-in", async () => {
      await failFrom(OWNER_IP, LOGIN_FAILURE_LIMIT - 1);
      await limited.validateUser('owner', 'right', OWNER_IP);
      await failFrom(OWNER_IP, LOGIN_FAILURE_LIMIT - 1);

      await expect(
        limited.validateUser('owner', 'right', OWNER_IP),
      ).resolves.toBeInstanceOf(UserEntity);
    });

    it('counts a wrong password for a banned account like any other', async () => {
      jest
        .spyOn(userService, 'findByUsername')
        .mockResolvedValue(
          UserFactory.build({ username: 'owner', banned: true }),
        );

      for (let i = 0; i < LOGIN_FAILURE_LIMIT; i++) {
        expect(
          await limited.validateUser('owner', 'guess', ATTACKER),
        ).toBeNull();
      }
      mockBcrypt.compare.mockClear();
      await expect(
        limited.validateUser('owner', 'right', ATTACKER),
      ).rejects.toMatchObject({ status: 429 });
      expect(bcrypt.compare).not.toHaveBeenCalled();
    });

    it('fails open when Redis is down', async () => {
      redis.get.mockRejectedValue(new Error('down'));
      redis.incr.mockRejectedValue(new Error('down'));
      await failFrom(ATTACKER, LOGIN_FAILURE_LIMIT + 2);
      await expect(
        limited.validateUser('owner', 'right', ATTACKER),
      ).resolves.toBeInstanceOf(UserEntity);
    });

    describe('checkPassword (signed-in user)', () => {
      beforeEach(() => {
        jest.spyOn(userService, 'findById').mockResolvedValue(owner);
      });

      const failChecks = async (times = LOGIN_FAILURE_LIMIT) => {
        for (let i = 0; i < times; i++) {
          expect(await limited.checkPassword(owner.id, 'guess')).toBe(false);
        }
      };

      it('refuses even the right password with 429 once the limit is reached', async () => {
        await failChecks();
        mockBcrypt.compare.mockClear();

        await expect(
          limited.checkPassword(owner.id, 'right'),
        ).rejects.toMatchObject({ status: 429 });
        expect(bcrypt.compare).not.toHaveBeenCalled();
      });

      it('checks no more than the limit of guesses sent at once', async () => {
        mockBcrypt.compare.mockClear();

        const results = await Promise.allSettled(
          Array.from({ length: LOGIN_FAILURE_LIMIT * 3 }, () =>
            limited.checkPassword(owner.id, 'guess'),
          ),
        );

        expect(bcrypt.compare).toHaveBeenCalledTimes(LOGIN_FAILURE_LIMIT);
        expect(results.filter((r) => r.status === 'rejected')).toHaveLength(
          LOGIN_FAILURE_LIMIT * 2,
        );
      });

      it('fails open when Redis is down', async () => {
        redis.incr.mockRejectedValue(new Error('down'));
        await failChecks(LOGIN_FAILURE_LIMIT + 2);
        await expect(limited.checkPassword(owner.id, 'right')).resolves.toBe(
          true,
        );
      });

      it('clears the count on success', async () => {
        await failChecks(LOGIN_FAILURE_LIMIT - 1);
        await limited.checkPassword(owner.id, 'right');
        await failChecks(LOGIN_FAILURE_LIMIT - 1);

        await expect(limited.checkPassword(owner.id, 'right')).resolves.toBe(
          true,
        );
      });

      it('counts each user separately', async () => {
        await failChecks();

        await expect(limited.checkPassword('other', 'right')).resolves.toBe(
          true,
        );
      });

      it("is lifted with the user's sign-in locks (password reset)", async () => {
        await failChecks();

        await new AuthAttemptLimiter(
          redis as unknown as Redis,
          createMockConfigService({
            NODE_ENV: 'production',
          }) as unknown as ConfigService,
        ).clearGroup(loginFailureGroup(owner.username));

        await expect(limited.checkPassword(owner.id, 'right')).resolves.toBe(
          true,
        );
      });
    });

    it('locks at 10 failures in 15 minutes', () => {
      expect(LOGIN_FAILURE_LIMIT).toBe(10);
      expect(LOGIN_FAILURE_WINDOW_SECONDS).toBe(15 * 60);
    });
  });

  describe('an account without a password', () => {
    const user = UserFactory.build({ hashedPassword: null });

    it('fails a sign-in after the same bcrypt work as any other', async () => {
      userService.findByUsername.mockResolvedValue(user);
      mockBcrypt.compare.mockClear();

      await expect(
        service.validateUser(user.username, 'guess'),
      ).resolves.toBeNull();
      // Against the dummy hash: bcrypt throws on a null one
      expect(mockBcrypt.compare).toHaveBeenCalledWith(
        'guess',
        expect.any(String),
      );
    });

    it('answers a password check with NO_PASSWORD', async () => {
      userService.findById.mockResolvedValue(user);

      await expect(
        service.checkPassword(user.id, 'guess'),
      ).rejects.toMatchObject({
        response: expect.objectContaining({ errorCode: 'NO_PASSWORD' }),
      });
    });
  });

  describe('validateUser', () => {
    it('should return user entity when credentials are valid', async () => {
      const mockUser = UserFactory.build({
        username: 'testuser',
        hashedPassword: 'hashed-password',
      });

      jest.spyOn(userService, 'findByUsername').mockResolvedValue(mockUser);
      mockBcrypt.compare.mockResolvedValue(true as never);

      const result = await service.validateUser('TestUser', 'correct-password');

      expect(result).toBeInstanceOf(UserEntity);
      expect(result?.username).toBe(mockUser.username);
      expect(userService.findByUsername).toHaveBeenCalledWith('testuser');
      expect(bcrypt.compare).toHaveBeenCalledWith(
        'correct-password',
        mockUser.hashedPassword,
      );
    });

    it('should return null when user is not found and still run bcrypt for timing parity', async () => {
      jest.spyOn(userService, 'findByUsername').mockResolvedValue(null);
      mockBcrypt.compare.mockResolvedValue(false as never);

      const result = await service.validateUser('nonexistent', 'password');

      expect(result).toBeNull();
      // bcrypt.compare must still be called against a dummy hash to prevent timing-based user enumeration
      // The hash is dynamically generated at construction time, so we only verify the call shape
      expect(bcrypt.compare).toHaveBeenCalledWith(
        'password',
        expect.anything(),
      );
    });

    it('should return null when password is incorrect', async () => {
      const mockUser = UserFactory.build({
        username: 'testuser',
        hashedPassword: 'hashed-password',
      });

      jest.spyOn(userService, 'findByUsername').mockResolvedValue(mockUser);
      mockBcrypt.compare.mockResolvedValue(false as never);

      const result = await service.validateUser('testuser', 'wrong-password');

      expect(result).toBeNull();
      expect(bcrypt.compare).toHaveBeenCalledWith(
        'wrong-password',
        mockUser.hashedPassword,
      );
    });

    it('should convert username to lowercase before querying', async () => {
      const mockUser = UserFactory.build({ username: 'testuser' });

      jest.spyOn(userService, 'findByUsername').mockResolvedValue(mockUser);
      mockBcrypt.compare.mockResolvedValue(true as never);

      await service.validateUser('TESTUSER', 'password');

      expect(userService.findByUsername).toHaveBeenCalledWith('testuser');
    });
  });

  describe('login', () => {
    it('should generate JWT token with correct payload', () => {
      const user = new UserEntity(UserFactory.build());
      const mockToken = 'mock-jwt-token';

      jest.spyOn(jwtService, 'sign').mockReturnValue(mockToken);

      const result = service.login(user);

      expect(result).toBe(mockToken);
      expect(jwtService.sign).toHaveBeenCalledWith(
        expect.objectContaining({
          username: user.username,
          sub: user.id,
          role: user.role,
          jti: expect.any(String),
        }),
      );
      expect(jwtService.sign.mock.calls[0][0]).not.toHaveProperty('sid');
    });

    it('carries the issue time in milliseconds (iatMs, #562)', () => {
      jest.useFakeTimers({ now: Date.parse('2026-01-01T00:00:10.400Z') });
      try {
        const user = new UserEntity(UserFactory.build());
        jest.spyOn(jwtService, 'sign').mockReturnValue('mock-jwt-token');

        service.login(user, 'session-1');

        expect(jwtService.sign).toHaveBeenCalledWith(
          expect.objectContaining({
            iatMs: Date.parse('2026-01-01T00:00:10.400Z'),
          }),
        );
      } finally {
        jest.useRealTimers();
      }
    });

    it('should carry the session id as the sid claim', () => {
      const user = new UserEntity(UserFactory.build());
      jest.spyOn(jwtService, 'sign').mockReturnValue('mock-jwt-token');

      service.login(user, 'session-1');

      expect(jwtService.sign).toHaveBeenCalledWith(
        expect.objectContaining({ sub: user.id, sid: 'session-1' }),
      );
    });
  });

  describe('prepareRefreshToken', () => {
    it('signs the issue time in milliseconds (iatMs, #562)', async () => {
      jest.spyOn(jwtService, 'sign').mockReturnValue('mock-refresh-token');
      mockBcrypt.hash.mockResolvedValue('hash' as never);
      const before = Date.now();

      await service.prepareRefreshToken('user-1');

      const [payload] = jwtService.sign.mock.calls[0] as unknown as [
        { iatMs: number },
      ];
      expect(payload.iatMs).toBeGreaterThanOrEqual(before);
      expect(payload.iatMs).toBeLessThanOrEqual(Date.now());
    });
  });

  describe('generateRefreshToken', () => {
    it('should generate refresh token and store hash in database', async () => {
      const userId = 'user-123';
      const mockRefreshToken = 'mock-refresh-token';
      const mockHash = 'hashed-token';

      jest.spyOn(jwtService, 'sign').mockReturnValue(mockRefreshToken);
      mockBcrypt.hash.mockResolvedValue(mockHash as never);
      mockDatabase.refreshToken.create.mockResolvedValue({
        id: 'token-id',
        userId,
        tokenHash: mockHash,
      });

      const result = await service.generateRefreshToken(userId);

      // A fresh login starts a new session (refresh token family)
      expect(result).toEqual({
        refreshToken: mockRefreshToken,
        sessionId: expect.any(String),
        replacedSessionIds: [],
      });
      expect(mockDatabase.refreshToken.create).toHaveBeenCalledWith({
        data: expect.objectContaining({ familyId: result.sessionId }),
      });
      expect(jwtService.sign).toHaveBeenCalledWith(
        expect.objectContaining({ sub: userId }),
        expect.objectContaining({
          secret: 'test-refresh-secret',
          expiresIn: '30d',
        }),
      );
      expect(bcrypt.hash).toHaveBeenCalledWith(mockRefreshToken, 10);
      expect(mockDatabase.refreshToken.create).toHaveBeenCalledTimes(1);
    });

    it('should use transaction client when provided', async () => {
      const userId = 'user-123';
      const mockTx = createMockDatabase();
      const mockRefreshToken = 'mock-refresh-token';
      const mockHash = 'hashed-token';

      jest.spyOn(jwtService, 'sign').mockReturnValue(mockRefreshToken);
      mockBcrypt.hash.mockResolvedValue(mockHash as never);
      mockTx.refreshToken.create.mockResolvedValue({
        id: 'token-id',
        userId,
        tokenHash: mockHash,
      });

      await service.generateRefreshToken(
        userId,
        undefined, // deviceInfo
        mockTx as unknown as Parameters<typeof service.generateRefreshToken>[2],
      );

      expect(mockTx.refreshToken.create).toHaveBeenCalled();
      expect(mockDatabase.refreshToken.create).not.toHaveBeenCalled();
    });

    it('stores a token prepared ahead without signing or hashing again', async () => {
      mockDatabase.refreshToken.create.mockResolvedValue({});

      const result = await service.generateRefreshToken(
        'user-123',
        undefined,
        undefined,
        'family-1',
        { id: 'jti-9', refreshToken: 'prepared-token', tokenHash: 'hash-9' },
      );

      expect(result).toEqual({
        refreshToken: 'prepared-token',
        sessionId: 'family-1',
        replacedSessionIds: [],
      });
      expect(jwtService.sign).not.toHaveBeenCalled();
      expect(bcrypt.hash).not.toHaveBeenCalled();
      expect(mockDatabase.refreshToken.create).toHaveBeenCalledWith({
        data: expect.objectContaining({
          id: 'jti-9',
          tokenHash: 'hash-9',
          familyId: 'family-1',
        }),
      });
    });

    describe('replacing the sessions of the same install (#563)', () => {
      const userId = 'user-123';
      const chrome =
        'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0.0.0';
      const deviceId = '3f2504e0-4f89-41d3-9a0c-0305e82c3301';

      beforeEach(() => {
        jest.spyOn(jwtService, 'sign').mockReturnValue('mock-refresh-token');
        mockBcrypt.hash.mockResolvedValue('hashed-token' as never);
        mockDatabase.refreshToken.create.mockResolvedValue({});
        mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 0 });
      });

      it('replaces the live sessions with the same device id, whole', async () => {
        mockDatabase.refreshToken.findMany.mockResolvedValue([
          { familyId: 'old-family' },
          { familyId: 'old-family' },
          { familyId: null },
        ]);

        const result = await service.generateRefreshToken(userId, {
          userAgent: chrome,
          deviceId,
        });

        expect(mockDatabase.refreshToken.findMany).toHaveBeenCalledWith({
          where: { userId, deviceId, consumed: false },
          select: { familyId: true },
        });
        // The whole session goes, with its consumed tokens
        expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
          where: { userId, familyId: { in: ['old-family'] } },
        });
        // For the caller to revoke once the transaction commits
        expect(result.replacedSessionIds).toEqual(['old-family']);
        expect(mockDatabase.refreshToken.create).toHaveBeenCalledWith({
          data: expect.objectContaining({ deviceId }),
        });
      });

      it('keeps sessions of other installs with the same user agent', async () => {
        // Only rows with this device id match; another install's session
        // (same user agent, other id) isn't among them
        mockDatabase.refreshToken.findMany.mockResolvedValue([]);

        const result = await service.generateRefreshToken(userId, {
          userAgent: chrome,
          deviceId,
        });

        expect(mockDatabase.refreshToken.findMany).toHaveBeenCalledWith(
          expect.objectContaining({
            where: expect.not.objectContaining({
              deviceName: expect.anything(),
            }),
          }),
        );
        expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
        expect(result.replacedSessionIds).toEqual([]);
      });

      it('replaces nothing without a device id (older clients, API users)', async () => {
        const result = await service.generateRefreshToken(userId, {
          userAgent: chrome,
          ipAddress: '1.2.3.4',
        });

        expect(mockDatabase.refreshToken.findMany).not.toHaveBeenCalled();
        expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
        expect(result.replacedSessionIds).toEqual([]);
        expect(mockDatabase.refreshToken.create).toHaveBeenCalledWith({
          data: expect.objectContaining({ deviceId: undefined }),
        });
      });

      it('replaces nothing on a rotation, which keeps the device id', async () => {
        const result = await service.generateRefreshToken(
          userId,
          { userAgent: chrome, deviceId },
          undefined,
          'existing-family-id',
        );

        expect(mockDatabase.refreshToken.findMany).not.toHaveBeenCalled();
        expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
        expect(result.replacedSessionIds).toEqual([]);
        expect(mockDatabase.refreshToken.create).toHaveBeenCalledWith({
          data: expect.objectContaining({
            deviceId,
            familyId: 'existing-family-id',
          }),
        });
      });
    });

    it('should NOT delete existing sessions when familyId is provided (token rotation)', async () => {
      const userId = 'user-123';
      const deviceInfo = {
        userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0.0.0',
        ipAddress: '1.2.3.4',
      };

      jest.spyOn(jwtService, 'sign').mockReturnValue('mock-refresh-token');
      mockBcrypt.hash.mockResolvedValue('hashed-token' as never);
      mockDatabase.refreshToken.create.mockResolvedValue({
        id: 'token-id',
        userId,
        tokenHash: 'hashed-token',
      });

      const result = await service.generateRefreshToken(
        userId,
        deviceInfo,
        undefined,
        'existing-family-id',
      );

      expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
      // Rotation stays in the session
      expect(result.sessionId).toBe('existing-family-id');
    });

    it('should generate unique jti for each token', async () => {
      const userId = 'user-123';
      const calls: Array<{ sub: string; jti: string }> = [];

      jest
        .spyOn(jwtService, 'sign')
        .mockImplementation((payload: { sub: string; jti: string }) => {
          calls.push(payload);
          return 'mock-token';
        });
      mockBcrypt.hash.mockResolvedValue('hash' as never);
      mockDatabase.refreshToken.create.mockResolvedValue({
        id: 'id',
        userId,
        tokenHash: 'hash',
        expiresAt: new Date(),
      });

      await service.generateRefreshToken(userId);
      await service.generateRefreshToken(userId);

      expect(calls[0]?.jti).toBeDefined();
      expect(calls[1]?.jti).toBeDefined();
      expect(calls[0]?.jti).not.toBe(calls[1]?.jti);
    });
  });

  describe('verifyRefreshToken', () => {
    it('should verify valid refresh token and return user with jti', async () => {
      const mockUser = UserFactory.build();
      const jti = 'token-jti-123';
      const refreshToken = 'valid-refresh-token';

      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue({
        sub: mockUser.id,
        jti,
        iat: 1_700_000_000,
      });
      jest.spyOn(userService, 'findById').mockResolvedValue(mockUser);

      const [user, returnedJti, issuedAt] =
        await service.verifyRefreshToken(refreshToken);

      expect(user).toBeInstanceOf(UserEntity);
      expect(user.id).toBe(mockUser.id);
      expect(returnedJti).toBe(jti);
      // Refresh checks the session's revocation against it
      expect(issuedAt).toBe(1_700_000_000);
      expect(jwtService.verifyAsync).toHaveBeenCalledWith(refreshToken, {
        secret: 'test-refresh-secret',
        ignoreExpiration: false,
      });
    });

    it('should throw UnauthorizedException when token verification fails', async () => {
      jest
        .spyOn(jwtService, 'verifyAsync')
        .mockResolvedValue(
          undefined as unknown as { sub: string; jti: string },
        );

      await expect(service.verifyRefreshToken('invalid-token')).rejects.toThrow(
        UnauthorizedException,
      );
    });

    it('should throw UnauthorizedException when user not found', async () => {
      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue({
        sub: 'nonexistent-user-id',
        jti: 'jti-123',
      });
      jest.spyOn(userService, 'findById').mockResolvedValue(null);

      const error = await service
        .verifyRefreshToken('valid-token')
        .catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getResponse()).not.toHaveProperty('errorCode');
    });

    it('codes a deleted account with ACCOUNT_DELETED only when asked', async () => {
      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue({
        sub: 'nonexistent-user-id',
        jti: 'jti-123',
      });
      jest.spyOn(userService, 'findById').mockResolvedValue(null);

      const error = await service
        .verifyRefreshToken('valid-token', { reportDeletedAccount: true })
        .catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getStatus()).toBe(401);
      expect(error.getResponse()).toMatchObject({
        errorCode: 'ACCOUNT_DELETED',
      });
    });

    // A refresh token that fails verification is a refused session (401),
    // not a server error: the client signs in again instead of retrying
    it.each([
      ['an expired', new TokenExpiredError('jwt expired', new Date(0))],
      ['a foreign-secret', new JsonWebTokenError('invalid signature')],
      ['a malformed', new JsonWebTokenError('invalid token')],
      ['a not yet valid', new NotBeforeError('jwt not active', new Date())],
    ])('maps %s token to UnauthorizedException', async (_, error) => {
      jest.spyOn(jwtService, 'verifyAsync').mockRejectedValue(error);

      await expect(service.verifyRefreshToken('token')).rejects.toThrow(
        UnauthorizedException,
      );
      expect(userService.findById).not.toHaveBeenCalled();
    });

    it.each([
      ['no sub', { jti: 'jti-123' }],
      ['no jti', { sub: 'user-1' }],
      ['a non-string sub', { sub: 42, jti: 'jti-123' }],
    ])('refuses a validly signed token with %s', async (_, payload) => {
      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue(payload);

      await expect(service.verifyRefreshToken('token')).rejects.toThrow(
        UnauthorizedException,
      );
      expect(userService.findById).not.toHaveBeenCalled();
    });

    it('passes a server error (e.g. the database) on as is', async () => {
      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue({
        sub: 'user-1',
        jti: 'jti-123',
      });
      const dbError = new Error('connection refused');
      jest.spyOn(userService, 'findById').mockRejectedValue(dbError);

      await expect(service.verifyRefreshToken('token')).rejects.toBe(dbError);
    });

    it('passes an unexpected verification error on as is', async () => {
      const error = new Error('secret provider failed');
      jest.spyOn(jwtService, 'verifyAsync').mockRejectedValue(error);

      await expect(service.verifyRefreshToken('token')).rejects.toBe(error);
    });
  });

  describe('validateRefreshToken', () => {
    it('should return full token record when token is valid and not expired', async () => {
      const jti = 'token-jti-123';
      const refreshToken = 'valid-token';
      const mockToken = RefreshTokenFactory.build({
        id: jti,
        expiresAt: new Date(Date.now() + 1000 * 60 * 60), // 1 hour from now
      });

      mockDatabase.refreshToken.findUnique.mockResolvedValue(mockToken);
      mockBcrypt.compare.mockResolvedValue(true as never);

      const result = await service.validateRefreshToken(jti, refreshToken);

      expect(result).toEqual(mockToken);
      expect(mockDatabase.refreshToken.findUnique).toHaveBeenCalledWith({
        where: { id: jti },
      });
      expect(bcrypt.compare).toHaveBeenCalledWith(
        refreshToken,
        mockToken.tokenHash,
      );
    });

    it('should return null when token is expired', async () => {
      const jti = 'expired-token-jti';
      const refreshToken = 'expired-token';
      const mockToken = RefreshTokenFactory.buildExpired({ id: jti });

      mockDatabase.refreshToken.findUnique.mockResolvedValue(mockToken);
      mockBcrypt.compare.mockResolvedValue(true as never);

      const result = await service.validateRefreshToken(jti, refreshToken);

      expect(result).toBeNull();
    });

    it('should return null when token not found in database', async () => {
      mockDatabase.refreshToken.findUnique.mockResolvedValue(null);
      mockBcrypt.compare.mockResolvedValue(false as never);

      const result = await service.validateRefreshToken('nonexistent', 'token');

      expect(result).toBeNull();
      // bcrypt.compare should still be called with dummy hash to prevent timing attacks
      expect(bcrypt.compare).toHaveBeenCalled();
    });

    it('should always call bcrypt.compare to prevent timing attacks (token exists)', async () => {
      const jti = 'existing-token';
      const mockToken = RefreshTokenFactory.build({ id: jti });

      mockDatabase.refreshToken.findUnique.mockResolvedValue(mockToken);
      mockBcrypt.compare.mockResolvedValue(true as never);

      await service.validateRefreshToken(jti, 'token');

      expect(bcrypt.compare).toHaveBeenCalledWith('token', mockToken.tokenHash);
    });

    it('should always call bcrypt.compare to prevent timing attacks (token missing)', async () => {
      mockDatabase.refreshToken.findUnique.mockResolvedValue(null);
      mockBcrypt.compare.mockResolvedValue(false as never);

      await service.validateRefreshToken('nonexistent', 'token');

      // Should compare against dummy hash when token not found
      // The hash is dynamically generated at construction time, so we only verify the call shape
      expect(bcrypt.compare).toHaveBeenCalledWith('token', expect.anything());
    });

    it('should return null when token hash does not match', async () => {
      const jti = 'token-jti-123';
      const refreshToken = 'wrong-token';
      const mockToken = RefreshTokenFactory.build({ id: jti });

      mockDatabase.refreshToken.findUnique.mockResolvedValue(mockToken);
      mockBcrypt.compare.mockResolvedValue(false as never);

      const result = await service.validateRefreshToken(jti, refreshToken);

      expect(result).toBeNull();
    });
  });

  describe('consumeRefreshToken', () => {
    it("marks the token consumed at the database's time and returns it", async () => {
      const dbNow = new Date('2030-01-01T00:00:00.000Z');
      const consumed = RefreshTokenFactory.build({
        id: 'token-jti-123',
        familyId: 'family-1',
        consumed: true,
        consumedAt: dbNow,
      });
      mockDatabase.$queryRaw.mockResolvedValue([{ now: dbNow }]);
      mockDatabase.refreshToken.update.mockResolvedValue(consumed);

      const result = await service.consumeRefreshToken(
        'token-jti-123',
        mockDatabase as any,
      );

      const [strings] = mockDatabase.$queryRaw.mock.calls[0];
      expect((strings as string[]).join('?')).toMatch(/clock_timestamp\(\)/);
      expect(mockDatabase.refreshToken.update).toHaveBeenCalledWith({
        where: { id: 'token-jti-123' },
        data: { consumed: true, consumedAt: dbNow },
      });
      expect(result).toEqual(consumed);
      // Validated before the transaction: no bcrypt under the locks
      expect(bcrypt.compare).not.toHaveBeenCalled();
    });
  });

  describe('reloadRefreshToken', () => {
    it('reads the token again, without bcrypt', async () => {
      const token = RefreshTokenFactory.build({ id: 'jti-1' });
      mockDatabase.refreshToken.findUnique.mockResolvedValue(token);

      await expect(
        service.reloadRefreshToken('jti-1', mockDatabase as any),
      ).resolves.toEqual(token);
      expect(mockDatabase.refreshToken.findUnique).toHaveBeenCalledWith({
        where: { id: 'jti-1' },
      });
      expect(bcrypt.compare).not.toHaveBeenCalled();
    });

    it.each([
      ['gone', null],
      [
        'expired',
        RefreshTokenFactory.build({ expiresAt: new Date(Date.now() - 1000) }),
      ],
    ])('returns null when it is %s', async (_, token) => {
      mockDatabase.refreshToken.findUnique.mockResolvedValue(token);

      await expect(
        service.reloadRefreshToken('jti-1', mockDatabase as any),
      ).resolves.toBeNull();
    });
  });

  describe('checkRefreshToken', () => {
    it('returns the token when it matches its hash', async () => {
      const token = RefreshTokenFactory.build({ id: 'jti-1' });
      mockDatabase.refreshToken.findUnique.mockResolvedValue(token);
      mockBcrypt.compare.mockResolvedValue(true as never);

      await expect(
        service.checkRefreshToken('jti-1', 'valid-token'),
      ).resolves.toEqual(token);
      expect(bcrypt.compare).toHaveBeenCalledWith(
        'valid-token',
        token.tokenHash,
      );
    });

    it('returns an expired token too (logout still deletes it)', async () => {
      const token = RefreshTokenFactory.build({
        id: 'jti-1',
        expiresAt: new Date(Date.now() - 1000),
      });
      mockDatabase.refreshToken.findUnique.mockResolvedValue(token);
      mockBcrypt.compare.mockResolvedValue(true as never);

      await expect(
        service.checkRefreshToken('jti-1', 'valid-token'),
      ).resolves.toEqual(token);
    });

    it('returns null when the token does not match its hash', async () => {
      mockDatabase.refreshToken.findUnique.mockResolvedValue(
        RefreshTokenFactory.build({ id: 'jti-1' }),
      );
      mockBcrypt.compare.mockResolvedValue(false as never);

      await expect(
        service.checkRefreshToken('jti-1', 'wrong-token'),
      ).resolves.toBeNull();
    });

    it('still runs bcrypt when the token does not exist (timing)', async () => {
      mockDatabase.refreshToken.findUnique.mockResolvedValue(null);
      mockBcrypt.compare.mockResolvedValue(true as never);

      await expect(
        service.checkRefreshToken('nonexistent', 'token'),
      ).resolves.toBeNull();
      expect(bcrypt.compare).toHaveBeenCalledWith('token', expect.anything());
    });
  });

  describe('deleteRefreshToken', () => {
    it("reads the token again under the caller's lock and deletes its family, without bcrypt", async () => {
      const jti = 'token-jti-123';
      const mockToken = RefreshTokenFactory.build({
        id: jti,
        familyId: 'family-1',
      });

      mockDatabase.refreshToken.findUnique.mockResolvedValue(mockToken);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 2 });

      const sessionId = await service.deleteRefreshToken(
        jti,
        mockDatabase as any,
      );

      expect(mockDatabase.refreshToken.findUnique).toHaveBeenCalledWith({
        where: { id: jti },
      });
      expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: {
          familyId: 'family-1',
        },
      });
      expect(sessionId).toBe('family-1');
      // Checked before the transaction (checkRefreshToken): no bcrypt
      // under the locks
      expect(bcrypt.compare).not.toHaveBeenCalled();
    });

    it('should delete single token when no familyId', async () => {
      const jti = 'token-jti-123';
      const mockToken = RefreshTokenFactory.build({ id: jti, familyId: null });

      mockDatabase.refreshToken.findUnique.mockResolvedValue(mockToken);
      mockDatabase.refreshToken.delete.mockResolvedValue(mockToken);

      const sessionId = await service.deleteRefreshToken(
        jti,
        mockDatabase as any,
      );

      expect(mockDatabase.refreshToken.delete).toHaveBeenCalledWith({
        where: { id: jti },
      });
      expect(sessionId).toBeNull();
    });

    it('throws UnauthorizedException when the token is gone (revoked since it was checked)', async () => {
      mockDatabase.refreshToken.findUnique.mockResolvedValue(null);

      await expect(
        service.deleteRefreshToken('nonexistent', mockDatabase as any),
      ).rejects.toThrow(UnauthorizedException);
      expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
      expect(mockDatabase.refreshToken.delete).not.toHaveBeenCalled();
    });

    it('uses the transaction client', async () => {
      const mockTx = createMockDatabase();
      const jti = 'token-jti-123';
      const mockToken = RefreshTokenFactory.build({
        id: jti,
        familyId: 'family-1',
      });

      mockTx.refreshToken.findUnique.mockResolvedValue(mockToken);
      mockTx.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await service.deleteRefreshToken(
        jti,
        mockTx as unknown as Parameters<typeof service.deleteRefreshToken>[1],
      );

      expect(mockTx.refreshToken.findUnique).toHaveBeenCalled();
      expect(mockTx.refreshToken.deleteMany).toHaveBeenCalled();
      expect(mockDatabase.refreshToken.findUnique).not.toHaveBeenCalled();
      expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
    });
  });

  describe('getUserSessions', () => {
    const base = Date.now();
    const at = (minutesAgo: number) => new Date(base - minutesAgo * 60_000);

    it('lists sessions by family, with the activity the delayed query picked', async () => {
      mockDatabase.refreshToken.findMany.mockResolvedValue([
        { id: 'live-a', familyId: 'family-a' },
        { id: 'live-b', familyId: 'family-b' },
      ]);
      mockDatabase.refreshToken.findFirst.mockResolvedValue({
        id: 'consumed-b',
        familyId: 'family-b',
      });
      mockDatabase.$queryRaw.mockResolvedValue([
        {
          familyId: 'family-a',
          deviceName: 'Chrome on Windows',
          ipAddress: '203.0.113.1',
          lastUsedAt: at(30),
          expiresAt: at(-60),
          sessionCreatedAt: at(600),
        },
        {
          familyId: 'family-b',
          deviceName: null,
          ipAddress: null,
          lastUsedAt: at(5),
          expiresAt: at(-60),
          sessionCreatedAt: at(10),
        },
      ]);

      const sessions = await service.getUserSessions('user-1', 'consumed-b');

      expect(sessions).toEqual([
        {
          id: 'family-b',
          deviceName: 'Unknown Device',
          ipAddress: null,
          createdAt: at(10),
          lastUsedAt: at(5),
          expiresAt: at(-60),
          // The current session, also when its cookie was rotated since
          isCurrent: true,
        },
        {
          id: 'family-a',
          deviceName: 'Chrome on Windows',
          ipAddress: '203.0.113.1',
          createdAt: at(600),
          lastUsedAt: at(30),
          expiresAt: at(-60),
          isCurrent: false,
        },
      ]);
      const [strings, ...values] = mockDatabase.$queryRaw.mock.calls[0];
      const sql = (strings as string[]).join('?');
      // Rotations newer than the delay don't show
      expect(sql).toMatch(/DISTINCT ON \(t."familyId"\)/);
      expect(sql).toMatch(/clock_timestamp\(\)/);
      expect(values).toEqual(
        expect.arrayContaining([
          SESSION_ACTIVITY_DELAY_MS / 1000,
          'user-1',
          ['family-a', 'family-b'],
        ]),
      );
      expect(SESSION_ACTIVITY_DELAY_MS).toBeGreaterThan(
        REFRESH_TOKEN_REUSE_GRACE_MS,
      );
    });

    it('lists a token without a family as a session of its own', async () => {
      mockDatabase.refreshToken.findMany.mockResolvedValue([
        {
          id: 'legacy',
          familyId: null,
          deviceName: 'Firefox',
          ipAddress: null,
          createdAt: at(60),
          lastUsedAt: at(60),
          expiresAt: at(-60),
        },
      ]);
      mockDatabase.refreshToken.findFirst.mockResolvedValue({
        id: 'legacy',
        familyId: null,
      });

      const sessions = await service.getUserSessions('user-1', 'legacy');

      expect(sessions).toEqual([
        expect.objectContaining({ id: 'legacy', isCurrent: true }),
      ]);
      expect(mockDatabase.$queryRaw).not.toHaveBeenCalled();
    });

    it('lists nothing without a live token', async () => {
      mockDatabase.refreshToken.findMany.mockResolvedValue([]);

      await expect(service.getUserSessions('user-1')).resolves.toEqual([]);
    });
  });

  describe('revokeSession', () => {
    it('should delete the whole family, revoke the session and disconnect it', async () => {
      mockDatabase.refreshToken.findFirst.mockResolvedValue({
        id: 'token-1',
        familyId: 'family-1',
        deviceId: 'device-1',
      });
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 3 });

      const result = await service.revokeSession('user-1', 'family-1');

      expect(result).toBe(true);
      // By session (family) id, or by a token id as before
      expect(mockDatabase.refreshToken.findFirst).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          OR: [{ familyId: 'family-1' }, { id: 'family-1' }],
        },
        select: { id: true, familyId: true, deviceId: true },
      });
      expect(signInNotices.forgetDevice).toHaveBeenCalledWith(
        'user-1',
        'device-1',
      );
      expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: { familyId: 'family-1', userId: 'user-1' },
      });
      expect(sessionRevocationService.revokeSessions).toHaveBeenCalledWith(
        'user-1',
        ['family-1'],
        'SESSION_REVOKED',
      );
    });

    it('should lock the user against refreshes before reading the session', async () => {
      mockDatabase.refreshToken.findFirst.mockResolvedValue({
        id: 'token-1',
        familyId: 'family-1',
      });
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await service.revokeSession('user-1', 'token-1');

      expect(mockDatabase.$transaction).toHaveBeenCalled();
      const [strings, userId] = mockDatabase.$queryRaw.mock.calls[0];
      expect((strings as string[]).join('?')).toMatch(/FOR NO KEY UPDATE/);
      expect(userId).toBe('user-1');
      expect(mockDatabase.$queryRaw.mock.invocationCallOrder[0]).toBeLessThan(
        mockDatabase.refreshToken.findFirst.mock.invocationCallOrder[0],
      );
    });

    it('should delete just the token when it has no family', async () => {
      mockDatabase.refreshToken.findFirst.mockResolvedValue({
        id: 'token-1',
        familyId: null,
      });
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 1 });

      await expect(service.revokeSession('user-1', 'token-1')).resolves.toBe(
        true,
      );
      expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: { id: 'token-1', userId: 'user-1' },
      });
      expect(sessionRevocationService.revokeSessions).not.toHaveBeenCalled();
    });

    it("should return false for another user's or an unknown session", async () => {
      mockDatabase.refreshToken.findFirst.mockResolvedValue(null);

      await expect(service.revokeSession('user-1', 'token-9')).resolves.toBe(
        false,
      );
      expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
      expect(sessionRevocationService.revokeSessions).not.toHaveBeenCalled();
    });
  });

  describe('revokeAllOtherSessions', () => {
    it('should revoke every other family and keep the current one', async () => {
      mockDatabase.refreshToken.findFirst.mockResolvedValue({
        familyId: 'current-family',
      });
      mockDatabase.refreshToken.findMany.mockResolvedValue([
        { familyId: 'current-family' }, // a consumed token of this session
        { familyId: 'family-a' },
        { familyId: 'family-a' },
        { familyId: 'family-b' },
        { familyId: null },
      ]);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 4 });

      const count = await service.revokeAllOtherSessions(
        'user-1',
        'current-token',
      );

      expect(count).toBe(4);
      expect(signInNotices.forgetDevices).toHaveBeenCalledWith('user-1');
      expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          id: { not: 'current-token' },
          OR: [
            { familyId: { in: ['family-a', 'family-b'] } },
            { familyId: null },
          ],
        },
      });
      expect(sessionRevocationService.revokeSessions).toHaveBeenCalledWith(
        'user-1',
        ['family-a', 'family-b'],
        'SESSION_REVOKED',
      );
    });

    it('should lock the user against refreshes before reading the sessions', async () => {
      mockDatabase.refreshToken.findFirst.mockResolvedValue(null);
      mockDatabase.refreshToken.findMany.mockResolvedValue([]);
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 0 });

      await service.revokeAllOtherSessions('user-1', 'current-token');

      expect(mockDatabase.$transaction).toHaveBeenCalled();
      const [strings, userId] = mockDatabase.$queryRaw.mock.calls[0];
      expect((strings as string[]).join('?')).toMatch(/FOR NO KEY UPDATE/);
      expect(userId).toBe('user-1');
      expect(mockDatabase.$queryRaw.mock.invocationCallOrder[0]).toBeLessThan(
        mockDatabase.refreshToken.findFirst.mock.invocationCallOrder[0],
      );
    });
  });

  describe('issueLoginTokens', () => {
    const user = new UserEntity(
      UserFactory.build({ hashedPassword: '$2b$10$checked-hash' }),
    );

    /** The SQL of the raw queries run, in order. */
    const rawQueries = () =>
      mockDatabase.$queryRaw.mock.calls.map(([strings]) =>
        (strings as string[]).join('?'),
      );

    const prepared = {
      id: 'jti-1',
      refreshToken: 'new-refresh-token',
      tokenHash: 'hash-1',
    };

    beforeEach(() => {
      jest.spyOn(service, 'prepareRefreshToken').mockResolvedValue(prepared);
      jest.spyOn(service, 'generateRefreshToken').mockResolvedValue({
        refreshToken: 'new-refresh-token',
        sessionId: 'family-1',
        replacedSessionIds: [],
      });
      jest.spyOn(service, 'login').mockReturnValue('new-access-token');
    });

    describe('a provider sign-in', () => {
      const current = { hashedPassword: null, banned: false };
      const signIn = () =>
        service.issueLoginTokens(
          new UserEntity(UserFactory.build({ hashedPassword: null })),
          {},
          { identityId: 'identity-1' },
        );

      it('is refused once its link is gone', async () => {
        mockDatabase.$queryRaw
          .mockResolvedValueOnce([current])
          .mockResolvedValueOnce([]);

        await expect(signIn()).rejects.toThrow(UnauthorizedException);
        // The session's row is written first (lock order), and rolled back
        expect(service.login).not.toHaveBeenCalled();
      });

      it('locks the link after the user', async () => {
        mockDatabase.$queryRaw
          .mockResolvedValueOnce([current])
          .mockResolvedValueOnce([{}]);

        await expect(signIn()).resolves.toMatchObject({
          refreshToken: 'new-refresh-token',
        });
        expect(rawQueries()).toEqual([
          expect.stringContaining('FROM "User"'),
          expect.stringMatching(/FROM "UserIdentity"[\s\S]*FOR SHARE/),
        ]);
      });
    });

    describe('sessions the sign-in replaces (same device id, #563)', () => {
      beforeEach(() => {
        mockDatabase.$queryRaw.mockResolvedValue([
          { hashedPassword: '$2b$10$checked-hash', banned: false },
        ]);
        (service.generateRefreshToken as jest.Mock).mockResolvedValue({
          refreshToken: 'new-refresh-token',
          sessionId: 'family-1',
          replacedSessionIds: ['old-family'],
        });
      });

      it('revokes them through the revocation service after the commit', async () => {
        const result = await service.issueLoginTokens(user, {
          deviceId: '3f2504e0-4f89-41d3-9a0c-0305e82c3301',
        });

        expect(result).toEqual({
          refreshToken: 'new-refresh-token',
          accessToken: 'new-access-token',
        });
        expect(sessionRevocationService.revokeSessions).toHaveBeenCalledWith(
          user.id,
          ['old-family'],
          'SESSION_REVOKED',
        );
        expect(
          sessionRevocationService.revokeSessions.mock.invocationCallOrder[0],
        ).toBeGreaterThan(
          mockDatabase.$transaction.mock.invocationCallOrder[0],
        );
      });

      it('still signs in when the revocation fails', async () => {
        sessionRevocationService.revokeSessions.mockRejectedValue(
          new Error('redis down'),
        );

        await expect(service.issueLoginTokens(user, {})).resolves.toEqual({
          refreshToken: 'new-refresh-token',
          accessToken: 'new-access-token',
        });
      });

      it('revokes nothing when nothing was replaced', async () => {
        (service.generateRefreshToken as jest.Mock).mockResolvedValue({
          refreshToken: 'new-refresh-token',
          sessionId: 'family-1',
          replacedSessionIds: [],
        });

        await service.issueLoginTokens(user, {});

        expect(sessionRevocationService.revokeSessions).not.toHaveBeenCalled();
      });
    });

    it('issues both tokens when the password is still the one checked', async () => {
      mockDatabase.$queryRaw.mockResolvedValue([
        { hashedPassword: '$2b$10$checked-hash', banned: false },
      ]);

      const result = await service.issueLoginTokens(user, {
        userAgent: 'Chrome',
      });

      expect(result).toEqual({
        refreshToken: 'new-refresh-token',
        accessToken: 'new-access-token',
      });
      expect(service.generateRefreshToken).toHaveBeenCalledWith(
        user.id,
        { userAgent: 'Chrome' },
        mockDatabase,
        undefined,
        prepared,
      );
      expect(service.login).toHaveBeenCalledWith(user, 'family-1');
    });

    it('hashes the refresh token before the transaction takes its locks', async () => {
      mockDatabase.$queryRaw.mockResolvedValue([
        { hashedPassword: '$2b$10$checked-hash', banned: false },
      ]);

      await service.issueLoginTokens(user, {});

      expect(service.prepareRefreshToken).toHaveBeenCalledWith(user.id);
      expect(
        (service.prepareRefreshToken as jest.Mock).mock.invocationCallOrder[0],
      ).toBeLessThan(mockDatabase.$transaction.mock.invocationCallOrder[0]);
    });

    it('locks the user (shared) before it issues anything', async () => {
      mockDatabase.$queryRaw.mockResolvedValue([
        { hashedPassword: '$2b$10$checked-hash', banned: false },
      ]);

      await service.issueLoginTokens(user, {});

      expect(mockDatabase.$transaction).toHaveBeenCalled();
      expect(rawQueries()).toEqual([
        expect.stringMatching(
          /SELECT "hashedPassword", "banned" FROM "User" WHERE "id" = \? FOR SHARE/,
        ),
      ]);
      expect(mockDatabase.$queryRaw.mock.calls[0][1]).toBe(user.id);
      expect(mockDatabase.$queryRaw.mock.invocationCallOrder[0]).toBeLessThan(
        (service.generateRefreshToken as jest.Mock).mock.invocationCallOrder[0],
      );
    });

    it.each([
      [
        'the password was changed since it was checked',
        [{ hashedPassword: '$2b$10$new-hash' }],
      ],
      ['the user is gone', []],
    ])('refuses when %s', async (_, rows) => {
      mockDatabase.$queryRaw.mockResolvedValue(rows);

      await expect(service.issueLoginTokens(user, {})).rejects.toThrow(
        UnauthorizedException,
      );
      expect(service.generateRefreshToken).not.toHaveBeenCalled();
      expect(service.login).not.toHaveBeenCalled();
    });

    it('refuses with ACCOUNT_BANNED when the user was banned since the password check', async () => {
      mockDatabase.$queryRaw.mockResolvedValue([
        { hashedPassword: '$2b$10$checked-hash', banned: true },
      ]);

      const error = await service.issueLoginTokens(user, {}).catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getStatus()).toBe(401);
      expect(error.getResponse()).toMatchObject({
        errorCode: 'ACCOUNT_BANNED',
      });
      expect(service.generateRefreshToken).not.toHaveBeenCalled();
      expect(service.login).not.toHaveBeenCalled();
    });

    it('signs the access token before the login commits', async () => {
      // A password reset waiting for the login sets its cutoff after the
      // commit: the access token must be older than that
      mockDatabase.$queryRaw.mockResolvedValue([
        { hashedPassword: '$2b$10$checked-hash', banned: false },
      ]);
      let committed = false;
      let committedWhenSigned: boolean | undefined;
      mockDatabase.$transaction.mockImplementation(async (callback: any) => {
        const result = await callback(mockDatabase);
        committed = true;
        return result;
      });
      (service.login as jest.Mock).mockImplementation(() => {
        committedWhenSigned = committed;
        return 'new-access-token';
      });

      await service.issueLoginTokens(user, {});

      expect(committedWhenSigned).toBe(false);
    });
  });

  describe('findGraceSuccessor', () => {
    const consumedAt = new Date();
    const presented = RefreshTokenFactory.build({
      id: 'jti-0',
      userId: 'user-1',
      familyId: 'family-1',
      consumed: true,
      consumedAt,
    });
    // The client that rotated jti-0 (stored on its successor) and asks again
    const client = { ipAddress: '203.0.113.1', userAgent: 'Chrome' };
    const now = new Date();
    const live = RefreshTokenFactory.build({
      id: 'jti-1',
      userId: 'user-1',
      familyId: 'family-1',
      consumed: false,
      consumedAt: null,
      expiresAt: new Date(Date.now() + 86_400_000),
      ...client,
    });
    const find = (tokenId = 'token-0', from = client) =>
      service.findGraceSuccessor(
        presented,
        tokenId,
        from,
        now,
        mockDatabase as any,
      );

    beforeEach(() => {
      mockDatabase.$queryRaw.mockResolvedValue([]);
      refreshTokenGraceService.isWithinGraceWindow.mockReturnValue(true);
      jwtService.verifyAsync.mockImplementation((token: string) =>
        Promise.resolve({
          sub: 'user-1',
          jti: token.replace('token-', 'jti-'),
          iat: 1_700_000_100,
        }),
      );
    });

    it('returns the token the presented one was rotated to, with its session', async () => {
      refreshTokenGraceService.recall.mockResolvedValue('token-1');
      mockDatabase.refreshToken.findUnique.mockResolvedValue(live);

      await expect(find()).resolves.toEqual({
        kind: 'found',
        refreshToken: 'token-1',
        sessionId: 'family-1',
        iat: 1_700_000_100,
      });
      expect(refreshTokenGraceService.recall).toHaveBeenCalledWith(
        'jti-0',
        'token-0',
      );
      expect(jwtService.verifyAsync).toHaveBeenCalledWith('token-1', {
        secret: 'test-refresh-secret',
      });
      // Locked, so a rotation of the successor in progress finishes first
      const [strings, id] = mockDatabase.$queryRaw.mock.calls[0];
      expect((strings as string[]).join('?')).toMatch(
        /FROM "RefreshToken" WHERE "id" = \? FOR UPDATE/,
      );
      expect(id).toBe('jti-1');
    });

    it('follows later rotations within the window to the live token', async () => {
      refreshTokenGraceService.recall.mockImplementation((jti: string) =>
        Promise.resolve(jti === 'jti-0' ? 'token-1' : 'token-2'),
      );
      mockDatabase.refreshToken.findUnique.mockImplementation(
        ({ where }: { where: { id: string } }) =>
          Promise.resolve(
            where.id === 'jti-1'
              ? { ...live, consumed: true, consumedAt: new Date() }
              : { ...live, id: 'jti-2' },
          ),
      );

      await expect(find()).resolves.toMatchObject({
        kind: 'found',
        refreshToken: 'token-2',
      });
      expect(refreshTokenGraceService.isWithinGraceWindow).toHaveBeenCalledWith(
        expect.any(Date),
        now,
      );
      expect(refreshTokenGraceService.recall).toHaveBeenLastCalledWith(
        'jti-1',
        'token-1',
      );
    });

    it.each([
      [
        'nothing is remembered for it',
        () => {
          refreshTokenGraceService.recall.mockResolvedValue(null);
        },
      ],
      [
        'the successor is gone (revoked)',
        () => {
          refreshTokenGraceService.recall.mockResolvedValue('token-1');
          mockDatabase.refreshToken.findUnique.mockResolvedValue(null);
        },
      ],
      [
        'the successor has expired',
        () => {
          refreshTokenGraceService.recall.mockResolvedValue('token-1');
          mockDatabase.refreshToken.findUnique.mockResolvedValue({
            ...live,
            expiresAt: new Date(Date.now() - 1000),
          });
        },
      ],
      [
        'the successor belongs to another session',
        () => {
          refreshTokenGraceService.recall.mockResolvedValue('token-1');
          mockDatabase.refreshToken.findUnique.mockResolvedValue({
            ...live,
            familyId: 'family-2',
          });
        },
      ],
      [
        'the successor is not a valid refresh token',
        () => {
          refreshTokenGraceService.recall.mockResolvedValue('token-1');
          jwtService.verifyAsync.mockRejectedValue(new Error('invalid'));
        },
      ],
      [
        'the successor was itself rotated outside the window',
        () => {
          refreshTokenGraceService.recall.mockResolvedValue('token-1');
          mockDatabase.refreshToken.findUnique.mockResolvedValue({
            ...live,
            consumed: true,
            consumedAt: new Date(Date.now() - 60_000),
          });
          refreshTokenGraceService.isWithinGraceWindow.mockReturnValue(false);
        },
      ],
    ])('finds none when %s', async (_, arrange) => {
      arrange();

      await expect(find()).resolves.toEqual({ kind: 'none' });
    });

    it.each([
      ['another IP address', { ...client, ipAddress: '198.51.100.7' }],
      ['another user agent', { ...client, userAgent: 'Firefox' }],
      ['no address', { ...client, ipAddress: '' }],
    ])(
      'refuses a client with %s than the rotation (a stolen token)',
      async (_, other) => {
        refreshTokenGraceService.recall.mockResolvedValue('token-1');
        mockDatabase.refreshToken.findUnique.mockResolvedValue(live);

        await expect(find('token-0', other)).resolves.toEqual({
          kind: 'other-client',
        });
      },
    );

    it('refuses a client that did not do a later rotation of the chain', async () => {
      refreshTokenGraceService.recall.mockImplementation((jti: string) =>
        Promise.resolve(jti === 'jti-0' ? 'token-1' : 'token-2'),
      );
      mockDatabase.refreshToken.findUnique.mockImplementation(
        ({ where }: { where: { id: string } }) =>
          Promise.resolve(
            where.id === 'jti-1'
              ? { ...live, consumed: true, consumedAt: new Date() }
              : { ...live, id: 'jti-2', ipAddress: '198.51.100.7' },
          ),
      );

      await expect(find()).resolves.toEqual({ kind: 'other-client' });
    });

    it('serves the same client from another address of its IPv6 /64', async () => {
      refreshTokenGraceService.recall.mockResolvedValue('token-1');
      mockDatabase.refreshToken.findUnique.mockResolvedValue({
        ...live,
        ipAddress: '2001:db8:5:6::10',
      });

      await expect(
        find('token-0', { ...client, ipAddress: '2001:db8:5:6:a:b:c:d' }),
      ).resolves.toMatchObject({ kind: 'found' });
    });

    it('gives up on an endless chain', async () => {
      refreshTokenGraceService.recall.mockResolvedValue('token-1');
      mockDatabase.refreshToken.findUnique.mockResolvedValue({
        ...live,
        consumed: true,
        consumedAt: new Date(),
      });

      await expect(find()).resolves.toEqual({ kind: 'none' });
    });
  });

  describe('revokeReusedSession', () => {
    it('deletes the session under the revocation lock, then revokes it and disconnects its sockets', async () => {
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 2 });

      await service.revokeReusedSession('user-1', 'family-1');

      expect(mockDatabase.$transaction).toHaveBeenCalled();
      const [strings, userId] = mockDatabase.$queryRaw.mock.calls[0];
      expect((strings as string[]).join('?')).toMatch(/FOR NO KEY UPDATE/);
      expect(userId).toBe('user-1');
      expect(mockDatabase.$queryRaw.mock.invocationCallOrder[0]).toBeLessThan(
        mockDatabase.refreshToken.deleteMany.mock.invocationCallOrder[0],
      );
      expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: { familyId: 'family-1', userId: 'user-1' },
      });
      expect(sessionRevocationService.revokeSessions).toHaveBeenCalledWith(
        'user-1',
        ['family-1'],
        'SESSION_REVOKED',
      );
      expect(
        mockDatabase.refreshToken.deleteMany.mock.invocationCallOrder[0],
      ).toBeLessThan(
        sessionRevocationService.revokeSessions.mock.invocationCallOrder[0],
      );
    });
  });

  describe('invalidateTokenFamily', () => {
    it('should delete all tokens in the family', async () => {
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 3 });

      const result = await service.invalidateTokenFamily('family-1');

      expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: { familyId: 'family-1' },
      });
      expect(result).toBe(3);
    });

    it('should use transaction client when provided', async () => {
      const mockTx = createMockDatabase();
      mockTx.refreshToken.deleteMany.mockResolvedValue({ count: 2 });

      const result = await service.invalidateTokenFamily(
        'family-1',
        mockTx as unknown as Parameters<
          typeof service.invalidateTokenFamily
        >[1],
      );

      expect(mockTx.refreshToken.deleteMany).toHaveBeenCalledWith({
        where: { familyId: 'family-1' },
      });
      expect(result).toBe(2);
      expect(mockDatabase.refreshToken.deleteMany).not.toHaveBeenCalled();
    });
  });

  describe('cleanExpiredTokens', () => {
    beforeEach(() => {
      mockDatabase.$queryRaw.mockResolvedValue([]);
      mockDatabase.$executeRaw.mockResolvedValue(0);
    });

    it('should delete expired and old consumed tokens and log counts', async () => {
      mockDatabase.refreshToken.deleteMany
        .mockResolvedValueOnce({ count: 5 })
        .mockResolvedValueOnce({ count: 3 });

      const loggerSpy = jest.spyOn(service['logger'], 'log');

      await service.cleanExpiredTokens();

      expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledTimes(2);
      expect(loggerSpy).toHaveBeenCalledWith(
        expect.stringContaining('5 expired'),
      );
      expect(loggerSpy).toHaveBeenCalledWith(
        expect.stringContaining('3 consumed'),
      );
    });

    it('should handle zero expired and consumed tokens', async () => {
      mockDatabase.refreshToken.deleteMany.mockResolvedValue({ count: 0 });

      const loggerSpy = jest.spyOn(service['logger'], 'log');

      await service.cleanExpiredTokens();

      expect(loggerSpy).toHaveBeenCalledWith(
        expect.stringContaining('0 expired'),
      );
      expect(loggerSpy).toHaveBeenCalledWith(
        expect.stringContaining('0 consumed'),
      );
    });
  });
});
