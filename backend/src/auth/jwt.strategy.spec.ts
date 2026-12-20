import { TestBed } from '@suites/unit';
import { JwtStrategy } from './jwt.strategy';
import { ConfigService } from '@nestjs/config';
import { UnauthorizedException } from '@nestjs/common';
import type { ArgumentsHost } from '@nestjs/common';
import { DatabaseService } from '@/database/database.service';
import { TokenBlacklistService } from './token-blacklist.service';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import { createMockDatabase } from '@/test-utils';
import { ApiExceptionFilter } from '@/common/filters/api-exception.filter';
import { ErrorCode } from '@semaphore-chat/shared';

describe('JwtStrategy', () => {
  let strategy: JwtStrategy;
  let mockDatabase: ReturnType<typeof createMockDatabase>;
  let mockTokenBlacklist: { isRevoked: jest.Mock; blacklist: jest.Mock };

  const mockConfigService = {
    get: jest.fn((key: string) => {
      if (key === 'JWT_SECRET') return 'test-secret-key';
      return null;
    }),
  };

  beforeEach(async () => {
    mockDatabase = createMockDatabase();
    mockTokenBlacklist = {
      isRevoked: jest.fn().mockResolvedValue(false),
      blacklist: jest.fn().mockResolvedValue(undefined),
    };

    const { unit } = await TestBed.solitary(JwtStrategy)
      .mock(ConfigService)
      .final(mockConfigService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .mock(TokenBlacklistService)
      .final(mockTokenBlacklist)
      .compile();

    strategy = unit;
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(strategy).toBeDefined();
  });

  describe('constructor', () => {
    it('should throw error when JWT_SECRET is not set', () => {
      const badConfigService = {
        get: jest.fn(() => null),
      };

      expect(() => {
        new JwtStrategy(
          badConfigService as any,
          mockDatabase as any,
          mockTokenBlacklist as any,
        );
      }).toThrow('JWT_SECRET not set');
    });

    it('should initialize with JWT_SECRET from config', () => {
      expect(mockConfigService.get).toHaveBeenCalledWith('JWT_SECRET');
      expect(strategy).toBeDefined();
    });
  });

  describe('JWT extractor precedence', () => {
    const getExtractor = (s: JwtStrategy) =>
      (s as any)._jwtFromRequest as (req: any) => string | null;

    it('should prefer Authorization header over cookie', () => {
      const extract = getExtractor(strategy);
      const req = {
        headers: { authorization: 'Bearer header-token' },
        cookies: { access_token: 'cookie-token' },
      };

      expect(extract(req)).toBe('header-token');
    });

    it('should fall back to cookie when no Authorization header', () => {
      const extract = getExtractor(strategy);
      const req = {
        headers: {},
        cookies: { access_token: 'cookie-token' },
      };

      expect(extract(req)).toBe('cookie-token');
    });

    it('should return null when no token source is available', () => {
      const extract = getExtractor(strategy);
      const req = {
        headers: {},
        cookies: {},
      };

      expect(extract(req)).toBeNull();
    });

    it('should not extract query param tokens', () => {
      const extract = getExtractor(strategy);
      const req = {
        headers: {},
        path: '/file/abc123',
        query: { token: 'query-token' },
        cookies: {},
      };

      expect(extract(req)).toBeNull();
    });
  });

  describe('validate', () => {
    it('should validate JWT payload and return user', async () => {
      const payload = {
        sub: 'user-123',
        username: 'testuser',
      };

      const mockUser = {
        id: 'user-123',
        username: 'testuser',
        email: 'test@example.com',
      };

      mockDatabase.user.findUnique.mockResolvedValue(mockUser);

      const result = await strategy.validate(payload);

      expect(result).toEqual(mockUser);
      expect(mockDatabase.user.findUnique).toHaveBeenCalledWith({
        where: { id: 'user-123' },
        select: { ...PUBLIC_USER_SELECT, banned: true },
      });
    });

    it('sends UNAUTHENTICATED for a deleted user', async () => {
      const payload = {
        sub: 'deleted-user',
        username: 'ghost',
      };

      mockDatabase.user.findUnique.mockResolvedValue(null);

      const error = await strategy.validate(payload).catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getStatus()).toBe(401);

      const adapter = {
        reply: jest.fn(),
        end: jest.fn(),
        isHeadersSent: jest.fn(() => false),
      };
      const filter = new ApiExceptionFilter();
      Object.assign(filter, { httpAdapterHost: { httpAdapter: adapter } });
      filter.catch(error, {
        getType: () => 'http',
        getArgByIndex: () => ({}),
      } as unknown as ArgumentsHost);

      expect(adapter.reply.mock.calls[0][1]).toMatchObject({
        statusCode: 401,
        message: 'Could not find user',
        errorCode: ErrorCode.UNAUTHENTICATED,
      });
    });

    it('does not turn a database error into a 401', async () => {
      const payload = {
        sub: 'non-existent-user',
        username: 'ghost',
      };

      mockDatabase.user.findUnique.mockRejectedValue(
        new Error('database unavailable'),
      );

      await expect(strategy.validate(payload)).rejects.toThrow(
        'database unavailable',
      );
      await expect(strategy.validate(payload)).rejects.not.toBeInstanceOf(
        UnauthorizedException,
      );
    });

    it('should validate multiple different users', async () => {
      const users = [
        { id: 'user-1', username: 'alice', email: 'alice@test.com' },
        { id: 'user-2', username: 'bob', email: 'bob@test.com' },
        { id: 'user-3', username: 'charlie', email: 'charlie@test.com' },
      ];

      for (const user of users) {
        mockDatabase.user.findUnique.mockResolvedValue(user);

        const result = await strategy.validate({
          sub: user.id,
          username: user.username,
        });

        expect(result).toEqual(user);
        expect(mockDatabase.user.findUnique).toHaveBeenCalledWith({
          where: { id: user.id },
          select: { ...PUBLIC_USER_SELECT, banned: true },
        });

        jest.clearAllMocks();
      }
    });

    it('should reject blacklisted tokens', async () => {
      const payload = {
        sub: 'user-123',
        username: 'testuser',
        jti: 'blacklisted-jti',
      };

      mockTokenBlacklist.isRevoked.mockResolvedValue(true);

      await expect(strategy.validate(payload)).rejects.toThrow(
        'Token has been revoked',
      );
      expect(mockTokenBlacklist.isRevoked).toHaveBeenCalledWith(payload);
      expect(mockDatabase.user.findUnique).not.toHaveBeenCalled();
    });

    it('should allow tokens that are not blacklisted', async () => {
      const payload = {
        sub: 'user-123',
        username: 'testuser',
        jti: 'valid-jti',
      };

      const mockUser = {
        id: 'user-123',
        username: 'testuser',
        email: 'test@example.com',
      };

      mockTokenBlacklist.isRevoked.mockResolvedValue(false);
      mockDatabase.user.findUnique.mockResolvedValue(mockUser);

      const result = await strategy.validate(payload);
      expect(result).toEqual(mockUser);
    });

    it('should handle payload with only sub field', async () => {
      const payload = {
        sub: 'user-456',
        username: 'anyname',
      };

      const mockUser = {
        id: 'user-456',
        username: 'actualname',
        email: 'actual@test.com',
      };

      mockDatabase.user.findUnique.mockResolvedValue(mockUser);

      const result = await strategy.validate(payload);

      // Should return actual user data from DB, not payload username
      expect(result.username).toBe('actualname');
      expect(result.id).toBe('user-456');
    });

    it('should reject banned users with UnauthorizedException', async () => {
      const payload = {
        sub: 'banned-user-id',
        username: 'banneduser',
      };

      const bannedUser = {
        id: 'banned-user-id',
        username: 'banneduser',
        banned: true,
      };

      mockDatabase.user.findUnique.mockResolvedValue(bannedUser);

      await expect(strategy.validate(payload)).rejects.toThrow(
        UnauthorizedException,
      );
      await expect(strategy.validate(payload)).rejects.toThrow(
        'Account has been banned',
      );
    });

    it('sends UNAUTHENTICATED for a banned user', async () => {
      const payload = {
        sub: 'banned-user-id',
        username: 'banneduser',
      };

      mockDatabase.user.findUnique.mockResolvedValue({
        id: 'banned-user-id',
        username: 'banneduser',
        banned: true,
      });

      const error = await strategy.validate(payload).catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getStatus()).toBe(401);

      const adapter = {
        reply: jest.fn(),
        end: jest.fn(),
        isHeadersSent: jest.fn(() => false),
      };
      const filter = new ApiExceptionFilter();
      Object.assign(filter, { httpAdapterHost: { httpAdapter: adapter } });
      filter.catch(error, {
        getType: () => 'http',
        getArgByIndex: () => ({}),
      } as unknown as ArgumentsHost);

      expect(adapter.reply.mock.calls[0][1]).toMatchObject({
        statusCode: 401,
        message: 'Account has been banned',
        errorCode: ErrorCode.UNAUTHENTICATED,
      });
    });

    it('should allow non-banned users', async () => {
      const payload = {
        sub: 'active-user-id',
        username: 'activeuser',
      };

      const activeUser = {
        id: 'active-user-id',
        username: 'activeuser',
        banned: false,
      };

      mockDatabase.user.findUnique.mockResolvedValue(activeUser);

      const result = await strategy.validate(payload);

      expect(result).toEqual(activeUser);
    });

    it('should use PUBLIC_USER_SELECT with banned field in database query', async () => {
      const payload = {
        sub: 'user-123',
        username: 'testuser',
      };

      const mockUser = {
        id: 'user-123',
        username: 'testuser',
      };

      mockDatabase.user.findUnique.mockResolvedValue(mockUser);

      await strategy.validate(payload);

      const callArgs = mockDatabase.user.findUnique.mock.calls[0][0];

      // Verify all PUBLIC_USER_SELECT fields are present
      expect(callArgs.select).toEqual(
        expect.objectContaining({
          id: true,
          username: true,
          role: true,
          avatarUrl: true,
          bannerUrl: true,
          lastSeen: true,
          displayName: true,
          bio: true,
          status: true,
        }),
      );

      // Verify banned field is explicitly selected (needed for the ban check)
      expect(callArgs.select.banned).toBe(true);

      // Verify sensitive fields are NOT selected
      expect(callArgs.select.hashedPassword).toBeUndefined();
      expect(callArgs.select.email).toBeUndefined();
    });

    it('should check revocation (session, user cutoff) when payload has no jti', async () => {
      const payload = {
        sub: 'user-123',
        username: 'testuser',
        // no jti field
      };

      const mockUser = {
        id: 'user-123',
        username: 'testuser',
      };

      mockDatabase.user.findUnique.mockResolvedValue(mockUser);

      await strategy.validate(payload);

      expect(mockTokenBlacklist.isRevoked).toHaveBeenCalledWith(payload);
    });
  });
});
