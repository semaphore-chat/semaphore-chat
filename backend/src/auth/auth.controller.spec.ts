import { ForbiddenException } from '@nestjs/common';
import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { AuthController } from './auth.controller';
import { AuthService } from './auth.service';
import { TokenBlacklistService } from './token-blacklist.service';
import { PasswordResetService } from './password-reset.service';
import { SessionRevocationService } from './session-revocation.service';
import { RefreshTokenGraceService } from './refresh-token-grace.service';
import { DeviceLoginGrantService } from './device-login-grant.service';
import { SignInNoticeService } from './sign-in-notice.service';
import { InstanceService } from '@/instance/instance.service';
import { DatabaseService } from '@/database/database.service';
import { JwtService } from '@nestjs/jwt';
import { BadRequestException, UnauthorizedException } from '@nestjs/common';
import { UserFactory, createMockDatabase } from '@/test-utils';
import { UserEntity } from '@/user/dto/user-response.dto';
import { AuthenticatedRequest } from '@/types';
import type { Request, Response } from 'express';
import { ErrorCode } from '@semaphore-chat/shared';

describe('AuthController', () => {
  let controller: AuthController;
  let authService: Mocked<AuthService>;
  let tokenBlacklistService: Mocked<TokenBlacklistService>;
  let jwtService: Mocked<JwtService>;
  let passwordResetService: Mocked<PasswordResetService>;
  let sessionRevocationService: Mocked<SessionRevocationService>;
  let refreshTokenGraceService: Mocked<RefreshTokenGraceService>;
  let deviceLoginGrantService: Mocked<DeviceLoginGrantService>;
  let mockDatabase: ReturnType<typeof createMockDatabase>;

  const mockUser = new UserEntity(UserFactory.build());
  const mockAccessToken = 'mock-access-token';
  const mockRefreshToken = 'mock-refresh-token';
  let signInNotices: Mocked<SignInNoticeService>;

  beforeEach(async () => {
    mockDatabase = createMockDatabase();

    const { unit, unitRef } = await TestBed.solitary(AuthController)
      .mock(DatabaseService)
      .final(mockDatabase)
      .compile();

    controller = unit;
    authService = unitRef.get(AuthService);
    tokenBlacklistService = unitRef.get(TokenBlacklistService);
    jwtService = unitRef.get(JwtService);
    passwordResetService = unitRef.get(PasswordResetService);
    sessionRevocationService = unitRef.get(SessionRevocationService);
    refreshTokenGraceService = unitRef.get(RefreshTokenGraceService);
    deviceLoginGrantService = unitRef.get(DeviceLoginGrantService);
    signInNotices = unitRef.get(SignInNoticeService);
    unitRef
      .get<InstanceService>(InstanceService)
      .getSettings.mockResolvedValue({ passwordSignIn: true } as never);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(controller).toBeDefined();
  });

  describe('login', () => {
    const mockReq = {
      user: mockUser,
      headers: {},
    } as any;

    const mockRes = {
      cookie: jest.fn(),
    } as any;

    beforeEach(() => {
      authService.issueLoginTokens.mockResolvedValue({
        refreshToken: mockRefreshToken,
        accessToken: mockAccessToken,
      });
    });

    it('should login web client and return only accessToken', async () => {
      const req = { ...mockReq, headers: { 'user-agent': 'Mozilla/5.0' } };
      const result = await controller.login(req, mockRes);

      // Issued for the user whose password was checked, serialized with
      // password resets (AuthService.issueLoginTokens)
      expect(authService.issueLoginTokens).toHaveBeenCalledWith(
        mockUser,
        expect.objectContaining({ userAgent: 'Mozilla/5.0' }),
      );
      expect(mockRes.cookie).toHaveBeenCalledWith(
        'refresh_token',
        mockRefreshToken,
        expect.objectContaining({
          httpOnly: true,
          sameSite: 'strict',
          path: '/',
        }),
      );
      expect(result).toEqual({ accessToken: mockAccessToken });
      expect(result).not.toHaveProperty('refreshToken');
    });

    it('announces a sign-in from a new device', async () => {
      signInNotices.isNewDevice.mockResolvedValue(true);

      await controller.login({ ...mockReq, ip: '203.0.113.5' }, mockRes);

      expect(signInNotices.announce).toHaveBeenCalledWith(
        mockUser.id,
        '203.0.113.5',
        mockAccessToken,
      );
    });

    it('announces nothing for a known device', async () => {
      signInNotices.isNewDevice.mockResolvedValue(false);

      await controller.login(mockReq, mockRes);

      expect(signInNotices.announce).not.toHaveBeenCalled();
    });

    it('passes a valid X-Device-Id on, lower-cased (#563)', async () => {
      const req = {
        ...mockReq,
        headers: {
          'user-agent': 'Mozilla/5.0',
          'x-device-id': '3F2504E0-4F89-41D3-9A0C-0305E82C3301',
        },
      };

      await controller.login(req, mockRes);

      expect(authService.issueLoginTokens).toHaveBeenCalledWith(
        mockUser,
        expect.objectContaining({
          deviceId: '3f2504e0-4f89-41d3-9a0c-0305e82c3301',
        }),
      );
    });

    it('ignores an invalid X-Device-Id (#563)', async () => {
      const req = {
        ...mockReq,
        headers: { 'user-agent': 'Mozilla/5.0', 'x-device-id': 'not-a-uuid' },
      };

      await controller.login(req, mockRes);

      expect(authService.issueLoginTokens).toHaveBeenCalledWith(
        mockUser,
        expect.objectContaining({ deviceId: undefined }),
      );
    });

    it('should login Electron client and return both tokens', async () => {
      const req = {
        ...mockReq,
        headers: { 'user-agent': 'Electron/25.0.0' },
      };
      const result = await controller.login(req, mockRes);

      expect(result).toEqual({
        accessToken: mockAccessToken,
        refreshToken: mockRefreshToken,
      });
      expect(mockRes.cookie).toHaveBeenCalled();
    });

    it('gives a native client the refresh token in the body and no cookies', async () => {
      const req = {
        ...mockReq,
        headers: {
          'user-agent': 'SemaphoreChat-Desktop/0.1',
          'x-client-type': 'desktop-native',
          'x-device-id': '3f2504e0-4f89-41d3-9a0c-0305e82c3301',
          'x-device-name': 'Work%20laptop',
        },
      };

      await expect(controller.login(req, mockRes)).resolves.toEqual({
        accessToken: mockAccessToken,
        refreshToken: mockRefreshToken,
      });
      expect(mockRes.cookie).not.toHaveBeenCalled();
      expect(authService.issueLoginTokens).toHaveBeenCalledWith(
        mockUser,
        expect.objectContaining({
          clientType: 'desktop-native',
          deviceName: 'Work laptop',
        }),
      );
    });

    it('refuses a native client without a device id before issuing anything', async () => {
      const req = {
        ...mockReq,
        headers: {
          'user-agent': 'SemaphoreChat-Desktop/0.1',
          'x-client-type': 'mobile-native',
        },
      };

      await expect(controller.login(req, mockRes)).rejects.toThrow(
        BadRequestException,
      );
      expect(authService.issueLoginTokens).not.toHaveBeenCalled();
    });

    it('ignores a device name from a web client', async () => {
      const req = {
        ...mockReq,
        headers: { 'user-agent': 'Mozilla/5.0', 'x-device-name': 'Forged' },
      };

      await controller.login(req, mockRes);

      expect(authService.issueLoginTokens).toHaveBeenCalledWith(
        mockUser,
        expect.objectContaining({ clientType: 'web', deviceName: undefined }),
      );
    });

    it('should set refresh token cookie with correct options', async () => {
      await controller.login(mockReq, mockRes);

      expect(mockRes.cookie).toHaveBeenCalledWith(
        'refresh_token',
        mockRefreshToken,
        expect.objectContaining({
          httpOnly: true,
          sameSite: 'strict',
          secure: false,
          maxAge: 30 * 24 * 60 * 60 * 1000,
          path: '/',
        }),
      );
    });

    it('should set no cookie when the tokens are refused', async () => {
      // The password changed while signing in
      authService.issueLoginTokens.mockRejectedValue(
        new UnauthorizedException(),
      );

      await expect(controller.login(mockReq, mockRes)).rejects.toThrow(
        UnauthorizedException,
      );
      expect(mockRes.cookie).not.toHaveBeenCalled();
    });

    it('refuses a banned login with ACCOUNT_BANNED and issues nothing', async () => {
      const req = {
        ...mockReq,
        user: new UserEntity(UserFactory.build({ banned: true })),
        headers: { 'user-agent': 'Mozilla/5.0' },
      };

      const error = await controller.login(req, mockRes).catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getStatus()).toBe(401);
      expect(error.getResponse()).toMatchObject({
        message: 'Account has been banned',
        errorCode: ErrorCode.ACCOUNT_BANNED,
      });
      expect(authService.issueLoginTokens).not.toHaveBeenCalled();
      expect(mockRes.cookie).not.toHaveBeenCalled();
    });

    it('answers a ban that lands while issuing tokens with ACCOUNT_BANNED', async () => {
      authService.issueLoginTokens.mockRejectedValue(
        new UnauthorizedException('Account has been banned', {
          description: 'Unauthorized',
          errorCode: ErrorCode.ACCOUNT_BANNED,
        }),
      );
      const req = {
        ...mockReq,
        headers: { 'user-agent': 'Mozilla/5.0' },
      };

      const error = await controller.login(req, mockRes).catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getResponse()).toMatchObject({
        errorCode: ErrorCode.ACCOUNT_BANNED,
      });
      expect(mockRes.cookie).not.toHaveBeenCalled();
    });
  });

  describe('refresh', () => {
    const mockReq = {
      headers: {},
      cookies: {},
      body: {},
    } as any;

    const mockRes = {
      cookie: jest.fn(),
    } as any;

    const jti = 'token-id-123';
    const newRefreshToken = 'new-refresh-token';

    const mockTokenRecord = {
      id: jti,
      userId: mockUser.id,
      tokenHash: 'hashed',
      familyId: 'family-123',
      consumed: false,
      consumedAt: null,
      expiresAt: new Date(Date.now() + 86400000),
      createdAt: new Date(),
      lastUsedAt: new Date(),
      deviceName: 'Chrome',
      userAgent: null,
      ipAddress: null,
      deviceId: null as string | null,
      clientType: null as string | null,
    };

    const refreshIssuedAt = 1_700_000_000;
    /** The database's clock (databaseNow). */
    const dbNow = new Date('2030-01-01T00:00:00.000Z');
    /** Whether the refresh transaction has committed. */
    let committed: boolean;

    /** The SQL of the raw queries run, in order. */
    const rawQueries = () =>
      mockDatabase.$queryRaw.mock.calls.map(([strings]) =>
        (strings as string[]).join('?'),
      );

    beforeEach(() => {
      committed = false;
      jest
        .spyOn(authService, 'verifyRefreshToken')
        .mockResolvedValue([mockUser, jti, refreshIssuedAt]);
      jest.spyOn(authService, 'login').mockReturnValue(mockAccessToken);
      mockDatabase.$transaction.mockImplementation(async (callback: any) => {
        const result = await callback(mockDatabase);
        committed = true;
        return result;
      });
      // The user row lock (session-lock.util), or the database's clock
      mockDatabase.$queryRaw.mockImplementation((strings: string[]) =>
        Promise.resolve(
          strings.join('?').includes('clock_timestamp()')
            ? [{ now: dbNow }]
            : [{ banned: false }],
        ),
      );
      tokenBlacklistService.isRevoked.mockResolvedValue(false);
      jest
        .spyOn(authService, 'validateRefreshToken')
        .mockResolvedValue(mockTokenRecord);
      jest
        .spyOn(authService, 'reloadRefreshToken')
        .mockResolvedValue(mockTokenRecord);
      jest
        .spyOn(authService, 'consumeRefreshToken')
        .mockResolvedValue(mockTokenRecord);
      jest.spyOn(authService, 'generateRefreshToken').mockResolvedValue({
        refreshToken: newRefreshToken,
        sessionId: 'family-123',
        replacedSessionIds: [],
      });
    });

    it('should refresh tokens from cookie for web client', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
        headers: { 'user-agent': 'Mozilla/5.0' },
      };

      const result = await controller.refresh(req, mockRes);

      expect(authService.verifyRefreshToken).toHaveBeenCalledWith(
        mockRefreshToken,
        { reportDeletedAccount: true },
      );
      expect(authService.validateRefreshToken).toHaveBeenCalledWith(
        jti,
        mockRefreshToken,
      );
      expect(authService.reloadRefreshToken).toHaveBeenCalledWith(
        jti,
        mockDatabase,
      );
      expect(authService.consumeRefreshToken).toHaveBeenCalledWith(
        jti,
        mockDatabase,
      );
      expect(authService.generateRefreshToken).toHaveBeenCalledWith(
        mockUser.id,
        expect.objectContaining({ userAgent: 'Mozilla/5.0' }),
        mockDatabase,
        'family-123',
      );
      // Same session: the new access token keeps the family's session id
      expect(authService.login).toHaveBeenCalledWith(mockUser, 'family-123');
      expect(result).toEqual({ accessToken: mockAccessToken });
    });

    it.each([
      [
        "keeps the session's device id",
        'aaaaaaaa-0000-4000-8000-000000000001',
        'aaaaaaaa-0000-4000-8000-000000000001',
      ],
      [
        "adopts the client's for a session without one",
        null,
        'bbbbbbbb-0000-4000-8000-000000000002',
      ],
    ])('a rotation %s (#563)', async (_label, stored, expected) => {
      jest
        .spyOn(authService, 'consumeRefreshToken')
        .mockResolvedValue({ ...mockTokenRecord, deviceId: stored });
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
        headers: {
          'user-agent': 'Mozilla/5.0',
          'x-device-id': 'bbbbbbbb-0000-4000-8000-000000000002',
        },
      };

      await controller.refresh(req, mockRes);

      expect(authService.generateRefreshToken).toHaveBeenCalledWith(
        mockUser.id,
        expect.objectContaining({ deviceId: expected }),
        mockDatabase,
        'family-123',
      );
    });

    it('should refuse to refresh for a banned user', async () => {
      const bannedUser = new UserEntity(UserFactory.build({ banned: true }));
      jest
        .spyOn(authService, 'verifyRefreshToken')
        .mockResolvedValue([bannedUser, jti]);
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      const error = await controller.refresh(req, mockRes).catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getStatus()).toBe(401);
      expect(error.getResponse()).toMatchObject({
        message: 'Account has been banned',
        errorCode: ErrorCode.ACCOUNT_BANNED,
      });
      expect(authService.consumeRefreshToken).not.toHaveBeenCalled();
      expect(authService.login).not.toHaveBeenCalled();
    });

    it('answers a deleted account at refresh with ACCOUNT_DELETED', async () => {
      jest.spyOn(authService, 'verifyRefreshToken').mockRejectedValue(
        new UnauthorizedException('Could not find user', {
          description: 'Unauthorized',
          errorCode: ErrorCode.ACCOUNT_DELETED,
        }),
      );
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      const error = await controller.refresh(req, mockRes).catch((e) => e);

      expect(error).toBeInstanceOf(UnauthorizedException);
      expect(error.getStatus()).toBe(401);
      expect(error.getResponse()).toMatchObject({
        errorCode: ErrorCode.ACCOUNT_DELETED,
      });
      expect(authService.verifyRefreshToken).toHaveBeenCalledWith(
        mockRefreshToken,
        { reportDeletedAccount: true },
      );
      expect(authService.login).not.toHaveBeenCalled();
    });

    it.each([
      ['deleted', [], ErrorCode.ACCOUNT_DELETED, 'Could not find user'],
      [
        'banned',
        [{ banned: true }],
        ErrorCode.ACCOUNT_BANNED,
        'Account has been banned',
      ],
    ])(
      'answers a user %s while the refresh transaction holds its lock',
      async (_label, lockRows, errorCode, message) => {
        mockDatabase.$queryRaw.mockResolvedValue(lockRows);
        const req = {
          ...mockReq,
          cookies: { refresh_token: mockRefreshToken },
        };

        const error = await controller.refresh(req, mockRes).catch((e) => e);

        expect(error).toBeInstanceOf(UnauthorizedException);
        expect(error.getStatus()).toBe(401);
        expect(error.getResponse()).toMatchObject({ message, errorCode });
        expect(authService.consumeRefreshToken).not.toHaveBeenCalled();
        expect(authService.login).not.toHaveBeenCalled();
      },
    );

    it('should refresh tokens from body for Electron client', async () => {
      const req = {
        ...mockReq,
        headers: { 'user-agent': 'Electron/25.0.0' },
        body: { refreshToken: mockRefreshToken },
      };

      const result = await controller.refresh(req, mockRes);

      expect(authService.verifyRefreshToken).toHaveBeenCalledWith(
        mockRefreshToken,
        { reportDeletedAccount: true },
      );
      expect(result).toEqual({
        accessToken: mockAccessToken,
        refreshToken: newRefreshToken,
      });
    });

    it('never answers a cookie with a body token, whatever the headers say', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
        headers: {
          'user-agent': 'Electron/25.0.0',
          'x-client-type': 'desktop-native',
        },
      };

      await expect(controller.refresh(req, mockRes)).resolves.toEqual({
        accessToken: mockAccessToken,
      });
      expect(mockRes.cookie).toHaveBeenCalledWith(
        'refresh_token',
        newRefreshToken,
        expect.any(Object),
      );
    });

    it('takes a body token from any client, and answers in the body', async () => {
      const req = {
        ...mockReq,
        headers: { 'user-agent': 'SemaphoreChat-Desktop/0.1' },
        body: { refreshToken: mockRefreshToken },
      };

      await expect(controller.refresh(req, mockRes)).resolves.toEqual({
        accessToken: mockAccessToken,
        refreshToken: newRefreshToken,
      });
    });

    it('sets no cookies for a native client', async () => {
      const req = {
        ...mockReq,
        headers: {
          'user-agent': 'SemaphoreChat-Desktop/0.1',
          'x-client-type': 'desktop-native',
        },
        body: { refreshToken: mockRefreshToken },
      };

      await controller.refresh(req, mockRes);

      expect(mockRes.cookie).not.toHaveBeenCalled();
    });

    it("keeps a native session's type and name through a rotation", async () => {
      jest.spyOn(authService, 'consumeRefreshToken').mockResolvedValue({
        ...mockTokenRecord,
        clientType: 'mobile-native',
        deviceName: "Zoë's iPhone",
      });
      const req = {
        ...mockReq,
        headers: { 'user-agent': 'SemaphoreChat-Mobile/0.1' },
        body: { refreshToken: mockRefreshToken },
      };

      await controller.refresh(req, mockRes);

      expect(authService.generateRefreshToken).toHaveBeenCalledWith(
        mockUser.id,
        expect.objectContaining({
          clientType: 'mobile-native',
          deviceName: "Zoë's iPhone",
        }),
        expect.anything(),
        'family-123',
      );
    });

    it('should throw UnauthorizedException when no refresh token provided', async () => {
      const req = { ...mockReq };

      await expect(controller.refresh(req, mockRes)).rejects.toThrow(
        UnauthorizedException,
      );
      await expect(controller.refresh(req, mockRes)).rejects.toThrow(
        'No refresh token provided',
      );
    });

    it('should throw when refresh token is invalid', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: 'invalid-token' },
      };

      jest.spyOn(authService, 'validateRefreshToken').mockResolvedValue(null);

      await expect(controller.refresh(req, mockRes)).rejects.toThrow(
        UnauthorizedException,
      );
      await expect(controller.refresh(req, mockRes)).rejects.toThrow(
        'Invalid refresh token',
      );
      expect(mockDatabase.$transaction).not.toHaveBeenCalled();
    });

    it('checks the token against its hash (bcrypt) before the transaction', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      await controller.refresh(req, mockRes);

      // Refreshes waiting on the token's lock don't hold a connection
      // through a bcrypt compare
      expect(
        authService.validateRefreshToken.mock.invocationCallOrder[0],
      ).toBeLessThan(mockDatabase.$transaction.mock.invocationCallOrder[0]);
    });

    it('refuses a token deleted (revoked) since it was checked', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };
      authService.reloadRefreshToken.mockResolvedValue(null);

      await expect(controller.refresh(req, mockRes)).rejects.toThrow(
        'Invalid refresh token',
      );
      expect(authService.consumeRefreshToken).not.toHaveBeenCalled();
      expect(authService.login).not.toHaveBeenCalled();
    });

    it('should use transaction for token rotation', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      await controller.refresh(req, mockRes);

      expect(mockDatabase.$transaction).toHaveBeenCalled();
    });

    it('should set new refresh cookie after refresh', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      await controller.refresh(req, mockRes);

      expect(mockRes.cookie).toHaveBeenCalledWith(
        'refresh_token',
        newRefreshToken,
        expect.any(Object),
      );
    });

    it('acts on the body token when a cookie comes with it', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
        body: { refreshToken: 'body-token' },
        headers: { 'user-agent': 'Mozilla/5.0' },
      };

      await expect(controller.refresh(req, mockRes)).resolves.toEqual({
        accessToken: mockAccessToken,
        refreshToken: newRefreshToken,
      });

      expect(authService.verifyRefreshToken).toHaveBeenCalledWith(
        'body-token',
        { reportDeletedAccount: true },
      );
    });

    describe('a token presented again after it was rotated', () => {
      const consumedRecord = {
        ...mockTokenRecord,
        consumed: true,
        consumedAt: new Date(),
      };
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      beforeEach(() => {
        // Consumed by the time it has the lock
        jest
          .spyOn(authService, 'reloadRefreshToken')
          .mockResolvedValue(consumedRecord);
      });

      describe('within the grace window (tabs sharing a cookie, a retry)', () => {
        beforeEach(() => {
          refreshTokenGraceService.isWithinGraceWindow.mockReturnValue(true);
          authService.findGraceSuccessor.mockResolvedValue({
            kind: 'found',
            refreshToken: 'successor-token',
            sessionId: 'family-123',
            iat: 1_700_000_100,
          });
        });

        it('returns the token it was rotated to, without rotating again', async () => {
          const result = await controller.refresh(
            {
              ...req,
              cookies: {},
              body: { refreshToken: mockRefreshToken },
              ip: '203.0.113.1',
              headers: { 'user-agent': 'Electron/25.0.0' },
            },
            mockRes,
          );

          // On the database's clock, which stamped the rotation
          expect(
            refreshTokenGraceService.isWithinGraceWindow,
          ).toHaveBeenCalledWith(consumedRecord.consumedAt, dbNow);
          // Only for the client that rotated it
          expect(authService.findGraceSuccessor).toHaveBeenCalledWith(
            consumedRecord,
            mockRefreshToken,
            expect.objectContaining({
              userAgent: 'Electron/25.0.0',
              ipAddress: '203.0.113.1',
            }),
            dbNow,
            mockDatabase,
          );
          expect(result).toEqual({
            accessToken: mockAccessToken,
            refreshToken: 'successor-token',
          });
          expect(mockRes.cookie).toHaveBeenCalledWith(
            'refresh_token',
            'successor-token',
            expect.any(Object),
          );
          // Same session, no new refresh token
          expect(authService.login).toHaveBeenCalledWith(
            mockUser,
            'family-123',
          );
          expect(authService.consumeRefreshToken).not.toHaveBeenCalled();
          expect(authService.generateRefreshToken).not.toHaveBeenCalled();
          expect(authService.revokeReusedSession).not.toHaveBeenCalled();
        });

        it('answers a cookie with its successor in a cookie only, whatever the headers say', async () => {
          const result = await controller.refresh(
            {
              ...req,
              ip: '203.0.113.1',
              headers: { 'user-agent': 'Electron/25.0.0' },
            },
            mockRes,
          );

          expect(result).toEqual({ accessToken: mockAccessToken });
          expect(mockRes.cookie).toHaveBeenCalledWith(
            'refresh_token',
            'successor-token',
            expect.any(Object),
          );
        });

        it('signs the access token before the transaction commits', async () => {
          let committedWhenSigned: boolean | undefined;
          authService.login.mockImplementation(() => {
            committedWhenSigned = committed;
            return mockAccessToken;
          });

          await controller.refresh(req, mockRes);

          expect(committedWhenSigned).toBe(false);
        });

        it('ends the whole session when another client presents it (a stolen token)', async () => {
          authService.findGraceSuccessor.mockResolvedValue({
            kind: 'other-client',
          });
          let committedWhenRevoked: boolean | undefined;
          authService.revokeReusedSession.mockImplementation(() => {
            committedWhenRevoked = committed;
            return Promise.resolve();
          });

          await expect(controller.refresh(req, mockRes)).rejects.toThrow(
            'Invalid refresh token',
          );

          expect(authService.revokeReusedSession).toHaveBeenCalledWith(
            mockUser.id,
            'family-123',
          );
          expect(committedWhenRevoked).toBe(true);
          expect(authService.login).not.toHaveBeenCalled();
          expect(mockRes.cookie).not.toHaveBeenCalled();
        });

        it('refuses, without ending the session, when there is nothing to hand out', async () => {
          authService.findGraceSuccessor.mockResolvedValue({ kind: 'none' });

          await expect(controller.refresh(req, mockRes)).rejects.toThrow(
            'Invalid refresh token',
          );
          expect(authService.login).not.toHaveBeenCalled();
          expect(authService.revokeReusedSession).not.toHaveBeenCalled();
          expect(
            sessionRevocationService.revokeSessions,
          ).not.toHaveBeenCalled();
        });

        it("refuses a revoked session's successor", async () => {
          tokenBlacklistService.isRevoked.mockResolvedValue(true);
          jest.spyOn(authService, 'invalidateTokenFamily').mockResolvedValue(1);

          await expect(controller.refresh(req, mockRes)).rejects.toThrow(
            'Invalid refresh token',
          );
          // Checked against the token it would hand out
          expect(tokenBlacklistService.isRevoked).toHaveBeenCalledWith({
            sub: mockUser.id,
            sid: 'family-123',
            iat: 1_700_000_100,
          });
          expect(authService.login).not.toHaveBeenCalled();
          expect(mockRes.cookie).not.toHaveBeenCalled();
        });
      });

      describe('after the grace window (a stolen token)', () => {
        beforeEach(() => {
          refreshTokenGraceService.isWithinGraceWindow.mockReturnValue(false);
        });

        it('ends the whole session after the transaction', async () => {
          let committedWhenRevoked: boolean | undefined;
          authService.revokeReusedSession.mockImplementation(() => {
            committedWhenRevoked = committed;
            return Promise.resolve();
          });

          await expect(controller.refresh(req, mockRes)).rejects.toThrow(
            UnauthorizedException,
          );

          // Refresh tokens deleted, access tokens revoked and sockets
          // disconnected (AuthService.revokeReusedSession), once the
          // refresh's locks are released
          expect(authService.revokeReusedSession).toHaveBeenCalledWith(
            mockUser.id,
            'family-123',
          );
          expect(committedWhenRevoked).toBe(true);
          expect(authService.findGraceSuccessor).not.toHaveBeenCalled();
          expect(authService.login).not.toHaveBeenCalled();
          expect(mockRes.cookie).not.toHaveBeenCalled();
        });

        it('deletes just the token when it has no session', async () => {
          jest
            .spyOn(authService, 'reloadRefreshToken')
            .mockResolvedValue({ ...consumedRecord, familyId: null });

          await expect(controller.refresh(req, mockRes)).rejects.toThrow(
            UnauthorizedException,
          );
          expect(authService.revokeReusedSession).not.toHaveBeenCalled();
          expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
            where: { id: jti },
          });
        });
      });
    });

    describe('racing a revocation', () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      it('locks the user (shared), then the token, before it reads the token', async () => {
        await controller.refresh(req, mockRes);

        expect(rawQueries()).toEqual([
          expect.stringMatching(/FROM "User" WHERE "id" = \? FOR SHARE/),
          // Refreshes with the same token (tabs sharing a cookie) go one at
          // a time
          expect.stringMatching(
            /FROM "RefreshToken" WHERE "id" = \? FOR UPDATE/,
          ),
        ]);
        expect(mockDatabase.$queryRaw.mock.calls[0][1]).toBe(mockUser.id);
        expect(mockDatabase.$queryRaw.mock.calls[1][1]).toBe(jti);
        expect(mockDatabase.$queryRaw.mock.invocationCallOrder[1]).toBeLessThan(
          authService.reloadRefreshToken.mock.invocationCallOrder[0],
        );
      });

      it('remembers the new token for the grace window before it commits', async () => {
        let committedWhenRemembered: boolean | undefined;
        refreshTokenGraceService.remember.mockImplementation(() => {
          committedWhenRemembered = committed;
          return Promise.resolve();
        });

        await controller.refresh(req, mockRes);

        // A refresh waiting for this one's lock finds it once it commits
        expect(refreshTokenGraceService.remember).toHaveBeenCalledWith(
          jti,
          mockRefreshToken,
          newRefreshToken,
        );
        expect(committedWhenRemembered).toBe(false);
      });

      it.each([
        ['deleted', []],
        ['banned', [{ banned: true }]],
      ])('refuses a user %s by the time it has the lock', async (_, rows) => {
        mockDatabase.$queryRaw.mockResolvedValue(rows);

        await expect(controller.refresh(req, mockRes)).rejects.toThrow(
          UnauthorizedException,
        );
        expect(authService.consumeRefreshToken).not.toHaveBeenCalled();
      });

      it('signs the access token before the rotation commits', async () => {
        // A password reset waiting for the rotation sets its cutoff after
        // the commit: the access token must be older than that
        let committedWhenSigned: boolean | undefined;
        authService.login.mockImplementation(() => {
          committedWhenSigned = committed;
          return mockAccessToken;
        });

        await controller.refresh(req, mockRes);

        expect(committedWhenSigned).toBe(false);
      });

      it('refuses a revoked session and deletes its tokens', async () => {
        tokenBlacklistService.isRevoked.mockResolvedValue(true);
        let committedWhenDeleted: boolean | undefined;
        jest
          .spyOn(authService, 'invalidateTokenFamily')
          .mockImplementation(() => {
            committedWhenDeleted = committed;
            return Promise.resolve(2);
          });

        await expect(controller.refresh(req, mockRes)).rejects.toThrow(
          'Invalid refresh token',
        );

        // The session (family) and the per-user cutoff, against when this
        // refresh token was issued
        expect(tokenBlacklistService.isRevoked).toHaveBeenCalledWith({
          sub: mockUser.id,
          sid: 'family-123',
          iat: refreshIssuedAt,
        });
        // After the tx, which holds a lock on the token
        expect(authService.invalidateTokenFamily).toHaveBeenCalledWith(
          'family-123',
        );
        expect(committedWhenDeleted).toBe(true);
        expect(authService.consumeRefreshToken).not.toHaveBeenCalled();
        expect(authService.login).not.toHaveBeenCalled();
      });

      it('checks the refresh token to the millisecond when it has iatMs (#562)', async () => {
        authService.verifyRefreshToken.mockResolvedValue([
          mockUser,
          jti,
          refreshIssuedAt,
          refreshIssuedAt * 1000 + 250,
        ]);

        await controller.refresh(req, mockRes);

        expect(tokenBlacklistService.isRevoked).toHaveBeenCalledWith({
          sub: mockUser.id,
          sid: 'family-123',
          iat: refreshIssuedAt,
          iatMs: refreshIssuedAt * 1000 + 250,
        });
      });

      it('deletes just the token of a revoked session without a family', async () => {
        jest
          .spyOn(authService, 'reloadRefreshToken')
          .mockResolvedValue({ ...mockTokenRecord, familyId: null });
        tokenBlacklistService.isRevoked.mockResolvedValue(true);

        await expect(controller.refresh(req, mockRes)).rejects.toThrow(
          UnauthorizedException,
        );

        expect(tokenBlacklistService.isRevoked).toHaveBeenCalledWith({
          sub: mockUser.id,
          sid: undefined,
          iat: refreshIssuedAt,
        });
        expect(mockDatabase.refreshToken.deleteMany).toHaveBeenCalledWith({
          where: { id: jti },
        });
      });
    });
  });

  describe('logout', () => {
    const mockReq = {
      cookies: {},
    } as any;

    const mockRes = {
      clearCookie: jest.fn(),
    } as any;

    const jti = 'token-id-123';
    const mockTokenRecord = {
      id: jti,
      userId: mockUser.id,
      tokenHash: 'hashed',
      familyId: 'family-123',
      consumed: false,
      consumedAt: null,
      expiresAt: new Date(Date.now() + 86400000),
      createdAt: new Date(),
      lastUsedAt: new Date(),
      deviceName: 'Chrome',
      userAgent: null,
      ipAddress: null,
      deviceId: null as string | null,
      clientType: null as string | null,
    };

    beforeEach(() => {
      mockDatabase.$transaction.mockImplementation((callback: any) => {
        return callback(mockDatabase);
      });
      jest
        .spyOn(authService, 'verifyRefreshToken')
        .mockResolvedValue([mockUser, jti]);
      jest
        .spyOn(authService, 'checkRefreshToken')
        .mockResolvedValue(mockTokenRecord);
      jest
        .spyOn(authService, 'deleteRefreshToken')
        .mockResolvedValue('family-123');
    });

    it('should logout and clear cookie when refresh token present', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      const result = await controller.logout(req, mockRes);

      expect(authService.verifyRefreshToken).toHaveBeenCalledWith(
        mockRefreshToken,
      );
      expect(authService.deleteRefreshToken).toHaveBeenCalledWith(
        jti,
        mockDatabase,
      );
      expect(mockRes.clearCookie).toHaveBeenCalledWith(
        'refresh_token',
        expect.objectContaining({
          path: '/',
          httpOnly: true,
          sameSite: 'strict',
        }),
      );
      expect(result).toEqual({ message: 'Logged out successfully' });
    });

    it('locks the user against refreshes before it deletes the session', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      await controller.logout(req, mockRes);

      const [strings, userId] = mockDatabase.$queryRaw.mock.calls[0];
      expect((strings as string[]).join('?')).toMatch(
        /FROM "User" WHERE "id" = \? FOR NO KEY UPDATE/,
      );
      expect(userId).toBe(mockUser.id);
      expect(mockDatabase.$queryRaw.mock.invocationCallOrder[0]).toBeLessThan(
        authService.deleteRefreshToken.mock.invocationCallOrder[0],
      );
    });

    it('checks the token against its hash (bcrypt) before the transaction takes its locks', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      await controller.logout(req, mockRes);

      // Refreshes and revocations waiting on the user's lock don't wait
      // through a bcrypt compare
      expect(authService.checkRefreshToken).toHaveBeenCalledWith(
        jti,
        mockRefreshToken,
      );
      expect(
        authService.checkRefreshToken.mock.invocationCallOrder[0],
      ).toBeLessThan(mockDatabase.$transaction.mock.invocationCallOrder[0]);
      expect(
        authService.verifyRefreshToken.mock.invocationCallOrder[0],
      ).toBeLessThan(mockDatabase.$transaction.mock.invocationCallOrder[0]);
    });

    it('takes no lock for a token that does not match its hash', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
        headers: {},
      };
      authService.checkRefreshToken.mockResolvedValue(null);

      const result = await controller.logout(req, mockRes);

      expect(result).toEqual({ message: 'Logged out successfully' });
      expect(mockDatabase.$transaction).not.toHaveBeenCalled();
      expect(authService.deleteRefreshToken).not.toHaveBeenCalled();
      expect(sessionRevocationService.revokeSessions).not.toHaveBeenCalled();
      expect(mockRes.clearCookie).toHaveBeenCalledWith(
        'refresh_token',
        expect.objectContaining({
          path: '/',
          httpOnly: true,
          sameSite: 'strict',
        }),
      );
    });

    it('still logs out when the token was deleted (revoked) since it was checked', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
        headers: {},
      };
      // Read again under the lock: gone
      authService.deleteRefreshToken.mockRejectedValue(
        new UnauthorizedException('Invalid refresh token'),
      );

      const result = await controller.logout(req, mockRes);

      expect(result).toEqual({ message: 'Logged out successfully' });
      expect(mockRes.clearCookie).toHaveBeenCalledWith(
        'refresh_token',
        expect.objectContaining({
          path: '/',
          httpOnly: true,
          sameSite: 'strict',
        }),
      );
    });

    it('should revoke the session and disconnect its sockets', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
        headers: {},
      };

      await controller.logout(req, mockRes);

      expect(sessionRevocationService.revokeSessions).toHaveBeenCalledWith(
        mockUser.id,
        ['family-123'],
        'LOGGED_OUT',
        [],
      );
    });

    it('should also disconnect sockets using the access token', async () => {
      const req = {
        ...mockReq,
        cookies: {
          refresh_token: mockRefreshToken,
          access_token: mockAccessToken,
        },
        headers: {},
      };
      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue({
        sub: mockUser.id,
        jti: 'access-jti',
        exp: Math.floor(Date.now() / 1000) + 3600,
      });

      await controller.logout(req, mockRes);

      expect(sessionRevocationService.revokeSessions).toHaveBeenCalledWith(
        mockUser.id,
        ['family-123'],
        'LOGGED_OUT',
        ['access-jti'],
      );
    });

    it('should disconnect sockets of the access token when there is no refresh token', async () => {
      const req = {
        ...mockReq,
        cookies: { access_token: mockAccessToken },
        headers: {},
      };
      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue({
        sub: mockUser.id,
        jti: 'access-jti',
        exp: Math.floor(Date.now() / 1000) + 3600,
      });

      await controller.logout(req, mockRes);

      // No session revoked: its refresh token still exists
      expect(sessionRevocationService.revokeSessions).toHaveBeenCalledWith(
        mockUser.id,
        [],
        'LOGGED_OUT',
        ['access-jti'],
      );
    });

    it('should not fail logout if revoking the session fails', async () => {
      sessionRevocationService.revokeSessions.mockRejectedValue(
        new Error('Redis down'),
      );
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
        headers: {},
      };

      await expect(controller.logout(req, mockRes)).resolves.toEqual({
        message: 'Logged out successfully',
      });
    });

    it('should logout Electron client using refresh token from body', async () => {
      const req = {
        ...mockReq,
        cookies: {},
        body: { refreshToken: mockRefreshToken },
      };

      const result = await controller.logout(req, mockRes);

      expect(authService.deleteRefreshToken).toHaveBeenCalledWith(
        jti,
        mockDatabase,
      );
      expect(result).toEqual({ message: 'Logged out successfully' });
    });

    it('should logout successfully when no refresh token present', async () => {
      const req = { ...mockReq, cookies: {} };

      const result = await controller.logout(req, mockRes);

      expect(authService.verifyRefreshToken).not.toHaveBeenCalled();
      expect(sessionRevocationService.revokeSessions).not.toHaveBeenCalled();
      // Should still clear access_token cookie even when no refresh token
      expect(mockRes.clearCookie).toHaveBeenCalledWith(
        'access_token',
        expect.objectContaining({ path: '/', httpOnly: true, sameSite: 'lax' }),
      );
      expect(result).toEqual({ message: 'Logged out successfully' });
    });

    it('should use transaction when removing refresh token', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: mockRefreshToken },
      };

      await controller.logout(req, mockRes);

      expect(mockDatabase.$transaction).toHaveBeenCalled();
    });

    it('should gracefully handle token verification failure during logout', async () => {
      const req = {
        ...mockReq,
        cookies: { refresh_token: 'invalid-token' },
      };

      jest
        .spyOn(authService, 'verifyRefreshToken')
        .mockRejectedValue(new UnauthorizedException('Invalid token'));

      const result = await controller.logout(req, mockRes);

      expect(result).toEqual({ message: 'Logged out successfully' });
      expect(mockRes.clearCookie).toHaveBeenCalledWith(
        'refresh_token',
        expect.objectContaining({
          path: '/',
          httpOnly: true,
          sameSite: 'strict',
        }),
      );
    });

    it('should blacklist access token from cookie on logout', async () => {
      const mockJti = 'access-token-jti';
      const mockExp = Math.floor(Date.now() / 1000) + 3600;
      const req = {
        ...mockReq,
        cookies: { access_token: mockAccessToken },
        headers: {},
      };

      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue({
        jti: mockJti,
        exp: mockExp,
      });
      jest
        .spyOn(tokenBlacklistService, 'blacklist')
        .mockResolvedValue(undefined);

      await controller.logout(req, mockRes);

      expect(jwtService.verifyAsync).toHaveBeenCalledWith(mockAccessToken);
      expect(tokenBlacklistService.blacklist).toHaveBeenCalledWith(
        mockJti,
        mockExp,
      );
    });

    it('should blacklist access token from Authorization header on logout', async () => {
      const mockJti = 'header-token-jti';
      const mockExp = Math.floor(Date.now() / 1000) + 3600;
      const req = {
        ...mockReq,
        cookies: {},
        headers: { authorization: `Bearer ${mockAccessToken}` },
      };

      jest.spyOn(jwtService, 'verifyAsync').mockResolvedValue({
        jti: mockJti,
        exp: mockExp,
      });
      jest
        .spyOn(tokenBlacklistService, 'blacklist')
        .mockResolvedValue(undefined);

      await controller.logout(req, mockRes);

      expect(tokenBlacklistService.blacklist).toHaveBeenCalledWith(
        mockJti,
        mockExp,
      );
    });

    it('should not fail logout if access token blacklisting fails', async () => {
      const req = {
        ...mockReq,
        cookies: { access_token: 'expired-or-invalid-token' },
        headers: {},
      };

      jest
        .spyOn(jwtService, 'verifyAsync')
        .mockRejectedValue(new Error('Token expired'));

      const result = await controller.logout(req, mockRes);

      expect(result).toEqual({ message: 'Logged out successfully' });
      expect(tokenBlacklistService.blacklist).not.toHaveBeenCalled();
    });

    it('should skip blacklisting when no access token is present', async () => {
      const req = {
        ...mockReq,
        cookies: {},
        headers: {},
      };

      await controller.logout(req, mockRes);

      expect(jwtService.verifyAsync).not.toHaveBeenCalled();
      expect(tokenBlacklistService.blacklist).not.toHaveBeenCalled();
    });
  });

  describe('forgotPassword', () => {
    it('always returns the same 200 message, regardless of what the service does', async () => {
      jest
        .spyOn(passwordResetService, 'requestReset')
        .mockResolvedValue(undefined);

      const result = await controller.forgotPassword(
        { email: 'someone@example.com' },
        { ip: '203.0.113.5' } as Request,
      );

      expect(passwordResetService.requestReset).toHaveBeenCalledWith(
        'someone@example.com',
        '203.0.113.5',
      );
      expect(result).toEqual({
        message:
          'If an account with that email exists, a reset link has been sent.',
      });
    });

    it('returns the identical response even when requestReset silently no-ops', async () => {
      // requestReset never throws / never signals whether the email existed
      // — this asserts the controller doesn't try to branch on it either.
      jest
        .spyOn(passwordResetService, 'requestReset')
        .mockResolvedValue(undefined);

      const result = await controller.forgotPassword(
        { email: 'unknown@example.com' },
        { ip: '203.0.113.5' } as Request,
      );

      expect(result).toEqual({
        message:
          'If an account with that email exists, a reset link has been sent.',
      });
    });
  });

  describe('resetPassword', () => {
    it('delegates to PasswordResetService and returns a success message', async () => {
      jest
        .spyOn(passwordResetService, 'resetPassword')
        .mockResolvedValue(undefined);

      const result = await controller.resetPassword({
        token: 'raw-token',
        newPassword: 'brand-new-password',
      });

      expect(passwordResetService.resetPassword).toHaveBeenCalledWith(
        'raw-token',
        'brand-new-password',
      );
      expect(result).toEqual({ message: 'Password has been reset.' });
    });

    it('propagates BadRequestException for an invalid/expired/used token', async () => {
      jest
        .spyOn(passwordResetService, 'resetPassword')
        .mockRejectedValue(
          new BadRequestException('Invalid or expired reset token'),
        );

      await expect(
        controller.resetPassword({
          token: 'bad-token',
          newPassword: 'brand-new-password',
        }),
      ).rejects.toThrow(BadRequestException);
    });
  });
  describe('desktop sign-in with browser', () => {
    const claims = {
      sub: mockUser.id,
      sid: 'session-1',
      jti: 'jti-1',
      iat: 1_700_000_000,
      iatMs: 1_700_000_000_000,
    };
    const dto = {
      codeChallenge: 'c'.repeat(43),
      codeChallengeMethod: 'S256' as const,
      password: 'the-password',
    };

    describe('authorizeDesktopLogin', () => {
      beforeEach(() => {
        authService.checkPassword.mockResolvedValue(true);
      });

      it('refuses a wrong password, with a 403 clients do not refresh on', async () => {
        jwtService.decode.mockReturnValue(claims);
        authService.checkPassword.mockResolvedValue(false);
        const req = {
          user: mockUser,
          headers: { authorization: 'Bearer header-token' },
        } as any;

        await expect(
          controller.authorizeDesktopLogin(req, dto),
        ).rejects.toThrow(ForbiddenException);
        expect(authService.checkPassword).toHaveBeenCalledWith(
          mockUser.id,
          'the-password',
        );
        expect(deviceLoginGrantService.createApproved).not.toHaveBeenCalled();
      });

      it("mints a code bound to the challenge and the approver's session", async () => {
        jwtService.decode.mockReturnValue(claims);
        deviceLoginGrantService.createApproved.mockResolvedValue({
          id: 'code-1',
          expiresInSeconds: 60,
        });
        const req = {
          user: mockUser,
          headers: { authorization: 'Bearer header-token' },
        } as any;

        await expect(
          controller.authorizeDesktopLogin(req, dto),
        ).resolves.toEqual({ code: 'code-1', expiresInSeconds: 60 });
        expect(jwtService.decode).toHaveBeenCalledWith('header-token');
        expect(deviceLoginGrantService.createApproved).toHaveBeenCalledWith(
          dto.codeChallenge,
          expect.objectContaining({ sub: mockUser.id, sid: 'session-1' }),
        );
      });

      it('refuses a request authenticated by the cookie alone (cross-site)', async () => {
        const req = {
          user: mockUser,
          headers: {},
          cookies: { access_token: 'cookie-token' },
        } as any;
        await expect(
          controller.authorizeDesktopLogin(req, dto),
        ).rejects.toThrow(UnauthorizedException);
        expect(deviceLoginGrantService.createApproved).not.toHaveBeenCalled();
      });

      it('refuses a bearer token of another user than the one authenticated', async () => {
        jwtService.decode.mockReturnValue({ ...claims, sub: 'someone-else' });
        const req = {
          user: mockUser,
          headers: { authorization: 'Bearer other-users-token' },
        } as any;
        await expect(
          controller.authorizeDesktopLogin(req, dto),
        ).rejects.toThrow(UnauthorizedException);
        expect(deviceLoginGrantService.createApproved).not.toHaveBeenCalled();
      });

      it('refuses a garbage bearer token even next to a valid cookie', async () => {
        // decode() of something that isn't a JWT
        jwtService.decode.mockReturnValue(null);
        const req = {
          user: mockUser,
          headers: { authorization: 'Bearer garbage' },
          cookies: { access_token: 'valid-cookie-token' },
        } as any;
        await expect(
          controller.authorizeDesktopLogin(req, dto),
        ).rejects.toThrow(UnauthorizedException);
        expect(jwtService.decode).toHaveBeenCalledWith('garbage');
        expect(deviceLoginGrantService.createApproved).not.toHaveBeenCalled();
      });

      it('refuses a token without a session', async () => {
        jwtService.decode.mockReturnValue({ ...claims, sid: undefined });
        const req = {
          user: mockUser,
          headers: { authorization: 'Bearer header-token' },
        } as any;
        await expect(
          controller.authorizeDesktopLogin(req, dto),
        ).rejects.toThrow(UnauthorizedException);
        expect(deviceLoginGrantService.createApproved).not.toHaveBeenCalled();
      });
    });

    describe('redeemDesktopLogin', () => {
      const body = { code: 'k'.repeat(43), codeVerifier: 'v'.repeat(43) };
      const electronReq = {
        headers: {
          'user-agent': 'Mozilla/5.0 Electron/39',
          'x-device-id': '6f1c2c86-1f1e-4c1a-9a51-6a6f1a3c2b11',
        },
        ip: '10.0.0.2',
      } as any;

      it("redeems with the redeeming device's info and returns both tokens to Electron", async () => {
        deviceLoginGrantService.redeem.mockResolvedValue({
          ok: true,
          refreshToken: mockRefreshToken,
          accessToken: mockAccessToken,
          userId: mockUser.id,
        });
        const res = { cookie: jest.fn() } as any;

        await expect(
          controller.redeemDesktopLogin(electronReq, res, body),
        ).resolves.toEqual({
          accessToken: mockAccessToken,
          refreshToken: mockRefreshToken,
        });
        expect(deviceLoginGrantService.redeem).toHaveBeenCalledWith(
          body.code,
          body.codeVerifier,
          {
            userAgent: 'Mozilla/5.0 Electron/39',
            ipAddress: '10.0.0.2',
            deviceId: '6f1c2c86-1f1e-4c1a-9a51-6a6f1a3c2b11',
            clientType: 'electron',
          },
        );
      });

      it("refuses a native client without a device id, and doesn't spend the code", async () => {
        const res = { cookie: jest.fn() } as any;
        const req = {
          headers: {
            'user-agent': 'SemaphoreChat-Desktop/0.1',
            'x-client-type': 'desktop-native',
          },
          ip: '10.0.0.2',
        } as any;

        await expect(
          controller.redeemDesktopLogin(req, res, body),
        ).rejects.toThrow(BadRequestException);
        expect(deviceLoginGrantService.redeem).not.toHaveBeenCalled();
      });

      it('keeps the refresh token out of the body for web clients', async () => {
        deviceLoginGrantService.redeem.mockResolvedValue({
          ok: true,
          refreshToken: mockRefreshToken,
          accessToken: mockAccessToken,
          userId: mockUser.id,
        });
        const res = { cookie: jest.fn() } as any;
        const req = {
          headers: { 'user-agent': 'Mozilla/5.0' },
          ip: '1.2.3.4',
        } as any;

        await expect(
          controller.redeemDesktopLogin(req, res, body),
        ).resolves.toEqual({ accessToken: mockAccessToken });
        expect(res.cookie).toHaveBeenCalledWith(
          'refresh_token',
          mockRefreshToken,
          expect.any(Object),
        );
      });

      it('answers every failure with the same 401', async () => {
        for (const reason of [
          'unknown-grant',
          'wrong-verifier',
          'approver-revoked',
          'user-unavailable',
        ] as const) {
          deviceLoginGrantService.redeem.mockResolvedValueOnce({
            ok: false,
            reason,
          });
          const error = await controller
            .redeemDesktopLogin(
              electronReq,
              { cookie: jest.fn() } as unknown as Response,
              body,
            )
            .catch((e) => e);
          expect(error).toBeInstanceOf(UnauthorizedException);
          expect(error.message).toBe('Invalid or expired sign-in code');
          expect(error.getResponse()).not.toHaveProperty('errorCode');
        }
      });
    });
  });

  describe('revokeAllOtherSessions', () => {
    it('answers 400 with a specific code, not 401, when the current session is unknown (#655)', async () => {
      // Signed in via bearer token, but no cookie and no usable `sid`
      const req = {
        user: mockUser,
        cookies: {},
        headers: { authorization: 'Bearer token-without-sid' },
        // The controller only reads cookies, headers and user.
      } as unknown as AuthenticatedRequest;
      jwtService.decode.mockReturnValue({ sub: mockUser.id });

      const error = await controller
        .revokeAllOtherSessions(req)
        .catch((e: unknown) => e);

      expect(error).toBeInstanceOf(BadRequestException);
      expect((error as BadRequestException).getStatus()).toBe(400);
      expect((error as BadRequestException).getResponse()).toMatchObject({
        statusCode: 400,
        message: 'Could not determine current session',
        errorCode: ErrorCode.CURRENT_SESSION_UNKNOWN,
      });
      expect(authService.revokeAllOtherSessions).not.toHaveBeenCalled();
    });
  });
});
