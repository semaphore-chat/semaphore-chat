import { TestBed } from '@suites/unit';
import { LivekitService } from './livekit.service';
import { ConfigService } from '@nestjs/config';
import { createMockConfigService } from '@/test-utils';
import { LivekitException } from './exceptions/livekit.exception';
import { AccessToken, TrackSource } from 'livekit-server-sdk';
import { ROOM_SERVICE_CLIENT } from './providers/room-service.provider';
import {
  LIVEKIT_ISSUED_AT_ATTRIBUTE,
  LIVEKIT_SESSION_ATTRIBUTE,
  LIVEKIT_SOUND_EVENTS_ATTRIBUTE,
  verifyIssuedAt,
  verifySessionId,
} from './livekit-token-attributes.util';

// Mock the livekit-server-sdk
jest.mock('livekit-server-sdk', () => {
  return {
    AccessToken: jest.fn().mockImplementation(() => {
      return {
        addGrant: jest.fn(),
        toJwt: jest.fn().mockResolvedValue('mock-jwt-token'),
      };
    }),
    TrackSource: {
      UNKNOWN: 0,
      CAMERA: 1,
      MICROPHONE: 2,
      SCREEN_SHARE: 3,
      SCREEN_SHARE_AUDIO: 4,
    },
  };
});

describe('LivekitService', () => {
  let service: LivekitService;
  let configService: any;

  const mockConfig = {
    LIVEKIT_API_KEY: 'test-api-key',
    LIVEKIT_API_SECRET: 'test-api-secret',
    LIVEKIT_URL: 'wss://test.livekit.cloud',
  };

  const mockRoomServiceClient = {
    getParticipant: jest.fn(),
    mutePublishedTrack: jest.fn(),
    removeParticipant: jest.fn(),
    listRooms: jest.fn(),
    listParticipants: jest.fn(),
    updateParticipant: jest.fn(),
    deleteRoom: jest.fn(),
  };

  beforeEach(async () => {
    jest.clearAllMocks();
    configService = createMockConfigService(mockConfig);

    const { unit } = await TestBed.solitary(LivekitService)
      .mock(ConfigService)
      .final(configService)
      .mock(ROOM_SERVICE_CLIENT)
      .final(mockRoomServiceClient)
      .compile();

    service = unit;
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('soundboard', () => {
    const attributesOfLastToken = () =>
      (
        (AccessToken as unknown as jest.Mock).mock.calls.at(-1) as [
          string,
          string,
          { attributes: Record<string, string> },
        ]
      )[2].attributes;
    const dto = { identity: 'user-123', roomId: 'room-456' };

    it('marks a token that asked for sound events', async () => {
      const result = await service.generateToken({
        ...dto,
        soundEvents: true,
      });
      expect(attributesOfLastToken()[LIVEKIT_SOUND_EVENTS_ATTRIBUTE]).toBe('1');
      expect(result.soundEvents).toBe(true);
    });

    it.each([undefined, false])(
      'leaves the mark off when soundEvents is %s, and still answers it',
      async (soundEvents) => {
        const result = await service.generateToken({ ...dto, soundEvents });
        expect(attributesOfLastToken()).not.toHaveProperty(
          LIVEKIT_SOUND_EVENTS_ATTRIBUTE,
        );
        expect(result.soundEvents).toBe(true);
      },
    );

    it.each([true, false, undefined])(
      'marks a token only when its app shows the replay notice (%s)',
      async (replayNotice) => {
        await service.generateToken({ ...dto, replayNotice });
        expect(attributesOfLastToken()['semaphore.replayNotice']).toBe(
          replayNotice ? '1' : undefined,
        );
      },
    );

    const capable = (identity: string) => ({
      identity,
      kind: 0,
      attributes: { [LIVEKIT_SOUND_EVENTS_ATTRIBUTE]: '1' },
    });
    const old = (identity: string, kind = 0) => ({
      identity,
      kind,
      attributes: {},
    });
    const recorder = {
      identity: 'replay-recorder-1',
      kind: 0,
      attributes: {},
      permission: {
        hidden: true,
        canPublish: false,
        canPublishData: false,
      },
    };
    const audience = (...participants: object[]) => {
      mockRoomServiceClient.listParticipants.mockResolvedValue(participants);
      return service.soundboardAudience('room-456', 'me');
    };

    it('finds no old listener when everyone plays events', async () => {
      await expect(audience(capable('me'), capable('a'))).resolves.toEqual({
        senderConnected: true,
        hasLegacyListener: false,
      });
    });

    it('finds one old listener', async () => {
      await expect(
        audience(capable('me'), capable('a'), old('b')),
      ).resolves.toEqual({ senderConnected: true, hasLegacyListener: true });
    });

    it('ignores the sender, the recorder, ingress and egress', async () => {
      await expect(
        audience(old('me'), recorder, old('in', 1), old('out', 2)),
      ).resolves.toEqual({ senderConnected: true, hasLegacyListener: false });
    });

    it('says when the sender is not connected', async () => {
      await expect(audience(capable('a'))).resolves.toMatchObject({
        senderConnected: false,
      });
    });

    it('treats a missing room as not connected', async () => {
      mockRoomServiceClient.listParticipants.mockRejectedValue(
        Object.assign(new Error('not found'), { status: 404 }),
      );
      await expect(
        service.soundboardAudience('room-456', 'me'),
      ).resolves.toEqual({ senderConnected: false, hasLegacyListener: false });
    });

    it('is null when LiveKit fails', async () => {
      mockRoomServiceClient.listParticipants.mockRejectedValue(
        new Error('down'),
      );
      await expect(
        service.soundboardAudience('room-456', 'me'),
      ).resolves.toBeNull();
    });

    it('is null when LiveKit takes over a second', async () => {
      jest.useFakeTimers();
      try {
        mockRoomServiceClient.listParticipants.mockReturnValue(
          new Promise(() => {}),
        );
        const result = service.soundboardAudience('room-456', 'me');
        await jest.advanceTimersByTimeAsync(1000);
        await expect(result).resolves.toBeNull();
      } finally {
        jest.useRealTimers();
      }
    });
  });

  describe('generateToken', () => {
    it('should generate token with default TTL', async () => {
      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
        name: 'Test User',
      };

      const result = await service.generateToken(createTokenDto);

      expect(result.token).toBe('mock-jwt-token');
      expect(result.identity).toBe(createTokenDto.identity);
      expect(result.roomId).toBe(createTokenDto.roomId);
      expect(result.url).toBe(mockConfig.LIVEKIT_URL);
      expect(result.expiresAt).toBeInstanceOf(Date);

      expect(AccessToken).toHaveBeenCalledWith(
        mockConfig.LIVEKIT_API_KEY,
        mockConfig.LIVEKIT_API_SECRET,
        {
          identity: createTokenDto.identity,
          name: createTokenDto.name,
          ttl: 3600, // Default 1 hour
          metadata: '{"isDeafened":false}',
          attributes: {
            [LIVEKIT_ISSUED_AT_ATTRIBUTE]: expect.any(String),
          },
        },
      );
    });

    it('refuses the identity prefix reserved for the replay recorder', async () => {
      await expect(
        service.generateToken({
          identity: 'replay-recorder-x',
          roomId: 'room-456',
        }),
      ).rejects.toThrow('Invalid participant identity');
      expect(AccessToken).not.toHaveBeenCalled();
    });

    it('signs the issue time into the token attributes', async () => {
      const before = Date.now();
      await service.generateToken({ identity: 'user-123', roomId: 'room-456' });
      const after = Date.now();

      const options = (AccessToken as jest.Mock).mock.calls[0][2] as {
        attributes: Record<string, string>;
      };
      const issuedAt = verifyIssuedAt(
        mockConfig.LIVEKIT_API_SECRET,
        'user-123',
        options.attributes[LIVEKIT_ISSUED_AT_ATTRIBUTE],
      );
      expect(issuedAt).not.toBeNull();
      expect(issuedAt).toBeGreaterThanOrEqual(before);
      expect(issuedAt).toBeLessThanOrEqual(after);
    });

    it("signs the caller's session into the token attributes", async () => {
      await service.generateToken(
        { identity: 'user-123', roomId: 'room-456' },
        'session-1',
      );

      const options = (AccessToken as jest.Mock).mock.calls[0][2] as {
        attributes: Record<string, string>;
      };
      expect(
        verifySessionId(
          mockConfig.LIVEKIT_API_SECRET,
          'user-123',
          options.attributes[LIVEKIT_SESSION_ATTRIBUTE],
        ),
      ).toBe('session-1');
    });

    it('omits the session attribute without a session', async () => {
      await service.generateToken({ identity: 'user-123', roomId: 'room-456' });

      const options = (AccessToken as jest.Mock).mock.calls[0][2] as {
        attributes: Record<string, string>;
      };
      expect(options.attributes).not.toHaveProperty(LIVEKIT_SESSION_ATTRIBUTE);
    });

    it('should generate token with custom TTL', async () => {
      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
        name: 'Test User',
        ttl: 7200, // 2 hours
      };

      const result = await service.generateToken(createTokenDto);

      expect(result.token).toBe('mock-jwt-token');
      expect(AccessToken).toHaveBeenCalledWith(
        mockConfig.LIVEKIT_API_KEY,
        mockConfig.LIVEKIT_API_SECRET,
        expect.objectContaining({
          ttl: 7200,
        }),
      );
    });

    it('should use identity as name when name not provided', async () => {
      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
      };

      await service.generateToken(createTokenDto);

      expect(AccessToken).toHaveBeenCalledWith(
        mockConfig.LIVEKIT_API_KEY,
        mockConfig.LIVEKIT_API_SECRET,
        expect.objectContaining({
          identity: 'user-123',
          name: 'user-123', // Should use identity as fallback
        }),
      );
    });

    it("doesn't let the participant change their own name, metadata or attributes, or send data", async () => {
      await service.generateToken({ identity: 'user-123', roomId: 'room-456' });

      const mockAccessTokenInstance = (AccessToken as jest.Mock).mock.results[
        (AccessToken as jest.Mock).mock.results.length - 1
      ].value;
      const grant = mockAccessTokenInstance.addGrant.mock.calls[0][0];
      expect(grant.canUpdateOwnMetadata).toBeFalsy();
      expect(grant.canPublishData).toBe(false);
    });

    it('presets the deafen metadata older clients set on join', async () => {
      await service.generateToken({ identity: 'user-123', roomId: 'room-456' });

      // Byte for byte what a client's JSON.stringify({ isDeafened: false })
      // makes: their setMetadata then resolves without the (refused) update
      expect(AccessToken).toHaveBeenCalledWith(
        mockConfig.LIVEKIT_API_KEY,
        mockConfig.LIVEKIT_API_SECRET,
        expect.objectContaining({
          metadata: JSON.stringify({ isDeafened: false }),
        }),
      );
    });

    it('should grant room permissions', async () => {
      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
        name: 'Test User',
      };

      await service.generateToken(createTokenDto);

      // Get the mock instance that was created
      const mockAccessTokenInstance = (AccessToken as jest.Mock).mock.results[
        (AccessToken as jest.Mock).mock.results.length - 1
      ].value;

      expect(mockAccessTokenInstance.addGrant).toHaveBeenCalledWith({
        room: 'room-456',
        roomJoin: true,
        canPublish: true,
        canSubscribe: true,
        canPublishData: false,
      });
    });

    it.each([
      [
        'subscribe-only (timed out)',
        { canPublish: false },
        { canPublish: false },
      ],
      [
        'only the granted sources',
        { canPublish: true, canPublishSources: [2, 3, 4] },
        { canPublish: true, canPublishSources: [2, 3, 4] },
      ],
    ])(
      'grants publishing from the PublishGrant: %s',
      async (_name, grant, expected) => {
        await service.generateToken(
          { identity: 'user-123', roomId: 'room-456' },
          undefined,
          grant,
        );

        const mockAccessTokenInstance = (AccessToken as jest.Mock).mock.results[
          (AccessToken as jest.Mock).mock.results.length - 1
        ].value;
        expect(mockAccessTokenInstance.addGrant).toHaveBeenCalledWith({
          room: 'room-456',
          roomJoin: true,
          ...expected,
          canSubscribe: true,
          canPublishData: false,
        });
      },
    );

    it('leaves the soundboard source out of the JWT grant, which cannot name it (#659)', async () => {
      await service.generateToken(
        { identity: 'user-123', roomId: 'room-456' },
        undefined,
        {
          canPublish: true,
          canPublishSources: [TrackSource.MICROPHONE, TrackSource.UNKNOWN],
        },
      );

      const mockAccessTokenInstance = (AccessToken as jest.Mock).mock.results[
        (AccessToken as jest.Mock).mock.results.length - 1
      ].value;
      expect(mockAccessTokenInstance.addGrant).toHaveBeenCalledWith(
        expect.objectContaining({
          canPublishSources: [TrackSource.MICROPHONE],
        }),
      );
    });

    it('should throw LivekitException when API key is missing', async () => {
      jest.spyOn(configService, 'get').mockImplementation((key: string) => {
        if (key === 'LIVEKIT_API_KEY') return undefined;
        return mockConfig[key as keyof typeof mockConfig];
      });

      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
      };

      await expect(service.generateToken(createTokenDto)).rejects.toThrow(
        LivekitException,
      );
      await expect(service.generateToken(createTokenDto)).rejects.toThrow(
        'LiveKit credentials not configured',
      );
    });

    it('should throw LivekitException when API secret is missing', async () => {
      jest.spyOn(configService, 'get').mockImplementation((key: string) => {
        if (key === 'LIVEKIT_API_SECRET') return undefined;
        return mockConfig[key as keyof typeof mockConfig];
      });

      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
      };

      await expect(service.generateToken(createTokenDto)).rejects.toThrow(
        LivekitException,
      );
    });

    it('should throw LivekitException when token generation fails', async () => {
      // Mock AccessToken to throw an error
      (AccessToken as jest.Mock).mockImplementationOnce(() => {
        throw new Error('Token generation error');
      });

      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
      };

      await expect(service.generateToken(createTokenDto)).rejects.toThrow(
        'Failed to generate token',
      );
    });

    it('should calculate correct expiration time', async () => {
      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
        ttl: 3600,
      };

      const beforeTime = Date.now();
      const result = await service.generateToken(createTokenDto);
      const afterTime = Date.now();

      const expectedExpiry = beforeTime + 3600 * 1000;
      const actualExpiry = result.expiresAt!.getTime();

      // Allow 1 second tolerance
      expect(actualExpiry).toBeGreaterThanOrEqual(expectedExpiry);
      expect(actualExpiry).toBeLessThanOrEqual(afterTime + 3600 * 1000);
    });

    it('should log token generation success', async () => {
      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
      };

      const loggerSpy = jest.spyOn(service['logger'], 'log');

      await service.generateToken(createTokenDto);

      expect(loggerSpy).toHaveBeenCalledWith(
        expect.stringContaining(
          'Generated token for user user-123 in room room-456',
        ),
      );
    });

    it('should log error when token generation fails', async () => {
      (AccessToken as jest.Mock).mockImplementationOnce(() => {
        throw new Error('Token error');
      });

      const loggerSpy = jest.spyOn(service['logger'], 'error');

      const createTokenDto = {
        identity: 'user-123',
        roomId: 'room-456',
      };

      await expect(service.generateToken(createTokenDto)).rejects.toThrow();

      expect(loggerSpy).toHaveBeenCalledWith(
        'Failed to generate LiveKit token',
        expect.any(Error),
      );
    });
  });

  describe('getConnectionInfo', () => {
    it('should return LiveKit URL', () => {
      const result = service.getConnectionInfo();

      expect(result).toEqual({
        url: mockConfig.LIVEKIT_URL,
      });
    });

    it('should return url as undefined when not configured', () => {
      jest.spyOn(configService, 'get').mockReturnValue(undefined);

      const result = service.getConnectionInfo();

      expect(result).toEqual({
        url: undefined,
      });
    });
  });

  describe('validateConfiguration', () => {
    it('should return true when all configuration is present', () => {
      const result = service.validateConfiguration();

      expect(result).toBe(true);
    });

    it('should return false when API key is missing', () => {
      jest.spyOn(configService, 'get').mockImplementation((key: string) => {
        if (key === 'LIVEKIT_API_KEY') return undefined;
        return mockConfig[key as keyof typeof mockConfig];
      });

      const result = service.validateConfiguration();

      expect(result).toBe(false);
    });

    it('should return false when API secret is missing', () => {
      jest.spyOn(configService, 'get').mockImplementation((key: string) => {
        if (key === 'LIVEKIT_API_SECRET') return undefined;
        return mockConfig[key as keyof typeof mockConfig];
      });

      const result = service.validateConfiguration();

      expect(result).toBe(false);
    });

    it('should return false when URL is missing', () => {
      jest.spyOn(configService, 'get').mockImplementation((key: string) => {
        if (key === 'LIVEKIT_URL') return undefined;
        return mockConfig[key as keyof typeof mockConfig];
      });

      const result = service.validateConfiguration();

      expect(result).toBe(false);
    });

    it('should log success when configuration is valid', () => {
      const loggerSpy = jest.spyOn(service['logger'], 'log');

      service.validateConfiguration();

      expect(loggerSpy).toHaveBeenCalledWith(
        'LiveKit configuration validated successfully',
      );
    });

    it('should log warning when configuration is incomplete', () => {
      jest.spyOn(configService, 'get').mockReturnValue(undefined);

      const loggerSpy = jest.spyOn(service['logger'], 'warn');

      service.validateConfiguration();

      expect(loggerSpy).toHaveBeenCalledWith(
        'LiveKit configuration incomplete',
      );
    });
  });

  describe('muteParticipant', () => {
    it('should mute participant microphone tracks', async () => {
      mockRoomServiceClient.getParticipant.mockResolvedValue({
        tracks: [
          { source: 2, sid: 'track-mic-1' }, // MICROPHONE
          { source: 1, sid: 'track-cam-1' }, // CAMERA — should be skipped
        ],
      });

      await service.muteParticipant('room-1', 'user-1');

      expect(mockRoomServiceClient.getParticipant).toHaveBeenCalledWith(
        'room-1',
        'user-1',
      );
      expect(mockRoomServiceClient.mutePublishedTrack).toHaveBeenCalledTimes(1);
      expect(mockRoomServiceClient.mutePublishedTrack).toHaveBeenCalledWith(
        'room-1',
        'user-1',
        'track-mic-1',
        true,
      );
    });

    it('never calls mutePublishedTrack with false', async () => {
      mockRoomServiceClient.getParticipant.mockResolvedValue({
        tracks: [{ source: 2, sid: 'track-mic-1' }],
      });

      await service.muteParticipant('room-1', 'user-1');

      expect(mockRoomServiceClient.mutePublishedTrack).not.toHaveBeenCalledWith(
        expect.anything(),
        expect.anything(),
        expect.anything(),
        false,
      );
    });

    it('should throw when roomServiceClient is not configured', async () => {
      // Create a service with null roomServiceClient using TestBed
      const { unit: serviceWithoutClient } = await TestBed.solitary(
        LivekitService,
      )
        .mock(ConfigService)
        .final(createMockConfigService(mockConfig))
        .mock(ROOM_SERVICE_CLIENT)
        .final(null as any)
        .compile();

      await expect(
        serviceWithoutClient.muteParticipant('room-1', 'user-1'),
      ).rejects.toThrow('LiveKit credentials not configured');
    });

    it('should throw LivekitException when getParticipant fails', async () => {
      mockRoomServiceClient.getParticipant.mockRejectedValue(
        new Error('Participant not found'),
      );

      await expect(service.muteParticipant('room-1', 'user-1')).rejects.toThrow(
        'Failed to mute participant',
      );
    });

    it('returns 404, not 500, when the participant is not in the room', async () => {
      // LiveKit's ServerError for an identity that isn't connected to the room
      mockRoomServiceClient.getParticipant.mockRejectedValue(
        Object.assign(new Error('participant not found'), {
          status: 404,
          code: 'not_found',
        }),
      );

      const error: unknown = await service
        .muteParticipant('room-1', 'user-1')
        .catch((e: unknown) => e);

      expect(error).toBeInstanceOf(LivekitException);
      expect((error as LivekitException).getStatus()).toBe(404);
      expect((error as LivekitException).message).toBe(
        'Participant is not in this voice channel',
      );
      expect(mockRoomServiceClient.mutePublishedTrack).not.toHaveBeenCalled();
    });

    it('should skip non-microphone tracks', async () => {
      mockRoomServiceClient.getParticipant.mockResolvedValue({
        tracks: [
          { source: 1, sid: 'track-cam' }, // CAMERA
          { source: 3, sid: 'track-screen' }, // SCREEN_SHARE
        ],
      });

      await service.muteParticipant('room-1', 'user-1');

      expect(mockRoomServiceClient.mutePublishedTrack).not.toHaveBeenCalled();
    });
  });

  describe('listParticipantIdentities', () => {
    it('returns the identities connected to the room', async () => {
      mockRoomServiceClient.listParticipants.mockResolvedValue([
        { identity: 'user-1' },
        { identity: 'user-2' },
      ]);

      await expect(
        service.listParticipantIdentities('voice-1'),
      ).resolves.toEqual(['user-1', 'user-2']);
      expect(mockRoomServiceClient.listParticipants).toHaveBeenCalledWith(
        'voice-1',
      );
    });

    it('leaves out the replay recorder, but not a look-alike that can publish', async () => {
      mockRoomServiceClient.listParticipants.mockResolvedValue([
        { identity: 'user-1' },
        {
          identity: 'replay-recorder-s1',
          permission: {
            hidden: true,
            canPublish: false,
            canPublishData: false,
          },
        },
        {
          identity: 'replay-recorder-s2',
          permission: { hidden: true, canPublish: true },
        },
      ]);

      await expect(
        service.listParticipantIdentities('voice-1'),
      ).resolves.toEqual(['user-1', 'replay-recorder-s2']);
    });

    it('returns [] when the room does not exist or LiveKit fails', async () => {
      mockRoomServiceClient.listParticipants.mockRejectedValue(
        new Error('requested room does not exist'),
      );

      await expect(
        service.listParticipantIdentities('voice-1'),
      ).resolves.toEqual([]);
    });
  });

  describe('roomSessions', () => {
    it('is who LiveKit has in the room, by identity', async () => {
      mockRoomServiceClient.listParticipants.mockResolvedValueOnce([
        { identity: 'user-1', sid: 'PA_1', joinedAt: BigInt(1_700_000_000) },
      ]);

      await expect(service.roomSessions('dm-1')).resolves.toEqual(
        new Map([['user-1', { sid: 'PA_1', joinedAt: 1_700_000_000_000 }]]),
      );
      expect(mockRoomServiceClient.listParticipants).toHaveBeenCalledWith(
        'dm-1',
      );
    });

    it('marks only the participants whose app shows the notice', async () => {
      mockRoomServiceClient.listParticipants.mockResolvedValueOnce([
        {
          identity: 'new',
          sid: 'PA_1',
          joinedAt: BigInt(1),
          attributes: { 'semaphore.replayNotice': '1' },
        },
        { identity: 'old', sid: 'PA_2', joinedAt: BigInt(1), attributes: {} },
      ]);

      const sessions = await service.roomSessions('dm-1');

      expect(sessions?.get('new')).toHaveProperty('replayNotice', true);
      expect(sessions?.get('old')).not.toHaveProperty('replayNotice');
    });

    it('is empty when LiveKit knows no such room', async () => {
      mockRoomServiceClient.listParticipants.mockRejectedValueOnce(
        Object.assign(new Error('room not found'), {
          status: 404,
          code: 'not_found',
        }),
      );

      await expect(service.roomSessions('dm-1')).resolves.toEqual(new Map());
    });

    it.each([
      ['is unreachable', new Error('connect ECONNREFUSED')],
      [
        "is hidden behind a proxy's 404",
        Object.assign(new Error('<html>'), { status: 404, code: undefined }),
      ],
      [
        'has no such route',
        Object.assign(new Error('no'), { status: 404, code: 'bad_route' }),
      ],
    ])('is null when LiveKit %s', async (_, error) => {
      mockRoomServiceClient.listParticipants.mockRejectedValueOnce(error);

      await expect(service.roomSessions('dm-1')).resolves.toBeNull();
    });
  });

  describe('listParticipantRooms', () => {
    it('returns the rooms the identity is in', async () => {
      mockRoomServiceClient.listRooms.mockResolvedValue([
        { name: 'voice-1' },
        { name: 'dm-1' },
        { name: 'other' },
      ]);
      mockRoomServiceClient.listParticipants.mockImplementation(
        (room: string) =>
          Promise.resolve(
            room === 'other'
              ? [{ identity: 'user-2' }]
              : [
                  { identity: 'user-2', attributes: { a: 'other' } },
                  { identity: 'user-1', attributes: { a: room } },
                ],
          ),
      );

      await expect(service.listParticipantRooms('user-1')).resolves.toEqual([
        { roomName: 'voice-1', attributes: { a: 'voice-1' } },
        { roomName: 'dm-1', attributes: { a: 'dm-1' } },
      ]);
    });

    it('skips rooms whose participants cannot be listed', async () => {
      mockRoomServiceClient.listRooms.mockResolvedValue([
        { name: 'gone' },
        { name: 'voice-1' },
      ]);
      mockRoomServiceClient.listParticipants.mockImplementation(
        (room: string) =>
          room === 'gone'
            ? Promise.reject(new Error('room not found'))
            : Promise.resolve([{ identity: 'user-1' }]),
      );

      await expect(service.listParticipantRooms('user-1')).resolves.toEqual([
        { roomName: 'voice-1', attributes: {} },
      ]);
    });

    it('returns [] when LiveKit is unreachable', async () => {
      mockRoomServiceClient.listRooms.mockRejectedValue(new Error('down'));

      await expect(service.listParticipantRooms('user-1')).resolves.toEqual([]);
    });

    it('returns [] when LiveKit is not configured', async () => {
      const { unit } = await TestBed.solitary(LivekitService)
        .mock(ConfigService)
        .final(configService)
        .mock(ROOM_SERVICE_CLIENT)
        .final(null as any)
        .compile();

      await expect(unit.listParticipantRooms('user-1')).resolves.toEqual([]);
    });
  });

  describe('setDeafenMetadata', () => {
    it("sets the participant's deafen metadata through the admin API", async () => {
      mockRoomServiceClient.updateParticipant.mockResolvedValueOnce({});

      await expect(
        service.setDeafenMetadata('room-1', 'user-1', true),
      ).resolves.toBe(true);

      expect(mockRoomServiceClient.updateParticipant).toHaveBeenCalledWith(
        'room-1',
        'user-1',
        { metadata: JSON.stringify({ isDeafened: true }) },
      );
    });

    it("is false for someone who isn't in the room, without throwing", async () => {
      mockRoomServiceClient.updateParticipant.mockRejectedValueOnce(
        Object.assign(new Error('participant not found'), { status: 404 }),
      );

      await expect(
        service.setDeafenMetadata('room-1', 'user-1', true),
      ).resolves.toBe(false);
    });

    it('is false when LiveKit fails, without throwing', async () => {
      mockRoomServiceClient.updateParticipant.mockRejectedValueOnce(
        new Error('down'),
      );

      await expect(
        service.setDeafenMetadata('room-1', 'user-1', false),
      ).resolves.toBe(false);
    });
  });

  describe('updatePublishPermissions', () => {
    it('makes a connected participant listen-only', async () => {
      await service.updatePublishPermissions('room-1', 'user-1', {
        canPublish: false,
      });

      expect(mockRoomServiceClient.updateParticipant).toHaveBeenCalledWith(
        'room-1',
        'user-1',
        undefined,
        {
          canSubscribe: true,
          canPublish: false,
          canPublishSources: [],
        },
      );
    });

    it('never grants metadata updates or data, and carries no metadata (deafen survives)', async () => {
      await service.updatePublishPermissions('room-1', 'user-1', {
        canPublish: true,
      });

      const [, , metadata, permission] =
        mockRoomServiceClient.updateParticipant.mock.calls[0];
      // LiveKit leaves the metadata alone when the request's is empty
      expect(metadata).toBeUndefined();
      expect(permission.canUpdateMetadata).toBeFalsy();
      expect(permission.canPublishData).toBeFalsy();
    });

    it('passes the allowed sources through', async () => {
      await service.updatePublishPermissions('room-1', 'user-1', {
        canPublish: true,
        canPublishSources: [2],
      });

      expect(mockRoomServiceClient.updateParticipant).toHaveBeenCalledWith(
        'room-1',
        'user-1',
        undefined,
        expect.objectContaining({ canPublish: true, canPublishSources: [2] }),
      );
    });

    it('throws when LiveKit refuses the update', async () => {
      mockRoomServiceClient.updateParticipant.mockRejectedValueOnce(
        new Error('participant not found'),
      );
      await expect(
        service.updatePublishPermissions('room-1', 'user-1', {
          canPublish: false,
        }),
      ).rejects.toThrow('Failed to update the participant publish permissions');
    });

    it('answers 404 when the participant or room is gone', async () => {
      mockRoomServiceClient.updateParticipant.mockRejectedValueOnce(
        Object.assign(new Error('not found'), { status: 404 }),
      );
      await expect(
        service.updatePublishPermissions('room-1', 'user-1', {
          canPublish: true,
        }),
      ).rejects.toMatchObject({
        message: 'Participant is not in this voice channel',
        status: 404,
      });
    });

    it('answers 500 for a 5xx from LiveKit', async () => {
      mockRoomServiceClient.updateParticipant.mockRejectedValueOnce(
        Object.assign(new Error('unavailable'), { status: 503 }),
      );
      await expect(
        service.updatePublishPermissions('room-1', 'user-1', {
          canPublish: true,
        }),
      ).rejects.toMatchObject({ status: 500 });
    });

    it('gives up on a hung LiveKit call instead of hanging', async () => {
      jest.useFakeTimers();
      try {
        mockRoomServiceClient.updateParticipant.mockImplementation(
          () => new Promise<void>(() => {}),
        );
        const errorSpy = jest.spyOn(service['logger'], 'error');

        const promise = service.updatePublishPermissions('room-1', 'user-1', {
          canPublish: false,
        });
        jest.advanceTimersByTime(5000);

        await expect(promise).rejects.toThrow(
          'Failed to update the participant publish permissions',
        );
        expect(errorSpy).toHaveBeenCalledWith(
          expect.stringContaining('timed out after 5000ms'),
        );
      } finally {
        jest.useRealTimers();
      }
    });
  });

  describe('removeParticipant', () => {
    it('should call roomServiceClient.removeParticipant with correct arguments', async () => {
      await service.removeParticipant('room-1', 'user-1');

      expect(mockRoomServiceClient.removeParticipant).toHaveBeenCalledWith(
        'room-1',
        'user-1',
      );
    });

    it('should log success when participant is removed', async () => {
      const loggerSpy = jest.spyOn(service['logger'], 'log');

      await service.removeParticipant('room-1', 'user-1');

      expect(loggerSpy).toHaveBeenCalledWith(
        'Removed participant user-1 from room room-1',
      );
    });

    it('should swallow errors and log a warning', async () => {
      mockRoomServiceClient.removeParticipant.mockRejectedValue(
        new Error('participant not found'),
      );
      const warnSpy = jest.spyOn(service['logger'], 'warn');

      await expect(
        service.removeParticipant('room-1', 'user-1'),
      ).resolves.toBeUndefined();

      expect(warnSpy).toHaveBeenCalledWith(
        expect.stringContaining('Failed to remove participant user-1'),
      );
    });

    it('should gracefully no-op when roomServiceClient is null', async () => {
      const { unit: serviceWithoutClient } = await TestBed.solitary(
        LivekitService,
      )
        .mock(ConfigService)
        .final(createMockConfigService(mockConfig))
        .mock(ROOM_SERVICE_CLIENT)
        .final(null as any)
        .compile();

      const warnSpy = jest.spyOn(serviceWithoutClient['logger'], 'warn');

      await expect(
        serviceWithoutClient.removeParticipant('room-1', 'user-1'),
      ).resolves.toBeUndefined();

      expect(warnSpy).toHaveBeenCalledWith(
        'LiveKit credentials not configured, cannot remove participant',
      );
    });

    it('gives up on a hung LiveKit call instead of hanging', async () => {
      jest.useFakeTimers();
      try {
        mockRoomServiceClient.removeParticipant.mockImplementation(
          () => new Promise<void>(() => {}),
        );
        const warnSpy = jest.spyOn(service['logger'], 'warn');

        const promise = service.removeParticipant('room-1', 'user-1');
        jest.advanceTimersByTime(5000);

        await expect(promise).resolves.toBeUndefined();
        expect(warnSpy).toHaveBeenCalledWith(
          expect.stringContaining('timed out after 5000ms'),
        );
      } finally {
        jest.useRealTimers();
      }
    });
  });

  describe('deleteRoom', () => {
    it('closes the room', async () => {
      await service.deleteRoom('voice-1');

      expect(mockRoomServiceClient.deleteRoom).toHaveBeenCalledWith('voice-1');
    });

    it('swallows errors and logs a warning', async () => {
      mockRoomServiceClient.deleteRoom.mockRejectedValue(
        new Error('room not found'),
      );
      const warnSpy = jest.spyOn(service['logger'], 'warn');

      await expect(service.deleteRoom('voice-1')).resolves.toBeUndefined();

      expect(warnSpy).toHaveBeenCalledWith(
        expect.stringContaining('Failed to delete LiveKit room voice-1'),
      );
    });

    it('logs and does nothing when LiveKit is not configured', async () => {
      const { unit: serviceWithoutClient } = await TestBed.solitary(
        LivekitService,
      )
        .mock(ConfigService)
        .final(createMockConfigService(mockConfig))
        .mock(ROOM_SERVICE_CLIENT)
        .final(null as any)
        .compile();
      const warnSpy = jest.spyOn(serviceWithoutClient['logger'], 'warn');

      await expect(
        serviceWithoutClient.deleteRoom('voice-1'),
      ).resolves.toBeUndefined();

      expect(warnSpy).toHaveBeenCalledWith(
        expect.stringContaining('LiveKit credentials not configured'),
      );
    });
  });

  describe('disconnectParticipant', () => {
    it('removes the participant from the room', async () => {
      mockRoomServiceClient.removeParticipant.mockResolvedValue(undefined);

      await service.disconnectParticipant('room-1', 'user-1');

      expect(mockRoomServiceClient.removeParticipant).toHaveBeenCalledWith(
        'room-1',
        'user-1',
      );
    });

    it('answers 404 when the participant is not in the call', async () => {
      mockRoomServiceClient.removeParticipant.mockRejectedValue(
        Object.assign(new Error('participant not found'), {
          status: 404,
          code: 'not_found',
        }),
      );

      const error: unknown = await service
        .disconnectParticipant('room-1', 'user-1')
        .catch((e: unknown) => e);

      expect(error).toBeInstanceOf(LivekitException);
      expect((error as LivekitException).getStatus()).toBe(404);
      expect((error as LivekitException).message).toBe(
        'Participant is not in this voice channel',
      );
    });

    it('answers 500 (and logs) on any other LiveKit failure', async () => {
      mockRoomServiceClient.removeParticipant.mockRejectedValue(
        new Error('down'),
      );
      const errorSpy = jest.spyOn(service['logger'], 'error');

      const error: unknown = await service
        .disconnectParticipant('room-1', 'user-1')
        .catch((e: unknown) => e);

      expect(error).toBeInstanceOf(LivekitException);
      expect((error as LivekitException).getStatus()).toBe(500);
      expect(errorSpy).toHaveBeenCalled();
    });

    it('answers 500 when LiveKit is not configured', async () => {
      const { unit: serviceWithoutClient } = await TestBed.solitary(
        LivekitService,
      )
        .mock(ConfigService)
        .final(createMockConfigService(mockConfig))
        .mock(ROOM_SERVICE_CLIENT)
        .final(null as any)
        .compile();

      await expect(
        serviceWithoutClient.disconnectParticipant('room-1', 'user-1'),
      ).rejects.toThrow('LiveKit credentials not configured');
    });
  });
});
