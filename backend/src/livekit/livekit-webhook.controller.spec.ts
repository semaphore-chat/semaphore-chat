import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { LivekitWebhookController } from './livekit-webhook.controller';
import { LivekitService } from './livekit.service';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { LivekitAccessService } from './livekit-access.service';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';

import { ConfigService } from '@nestjs/config';
import {
  BadRequestException,
  ForbiddenException,
  RawBodyRequest,
} from '@nestjs/common';
import { WebhookReceiver } from 'livekit-server-sdk';
import {
  LiveKitWebhookDto,
  LiveKitWebhookEvent,
} from './dto/livekit-webhook.dto';

// Mock the livekit-server-sdk module
jest.mock('livekit-server-sdk', () => ({
  WebhookReceiver: jest.fn().mockImplementation(() => ({
    receive: jest.fn(),
  })),
  // Real protocol values (used by publishGrantFor)
  TrackSource: {
    UNKNOWN: 0,
    CAMERA: 1,
    MICROPHONE: 2,
    SCREEN_SHARE: 3,
    SCREEN_SHARE_AUDIO: 4,
  },
}));

describe('LivekitWebhookController', () => {
  let controller: LivekitWebhookController;
  let livekitService: Mocked<LivekitService>;
  let livekitAccessService: Mocked<LivekitAccessService>;
  let voicePresenceService: Mocked<VoicePresenceService>;
  let channelAccessService: Mocked<ChannelAccessService>;
  let webhookReceiverMock: { receive: jest.Mock };

  const createMockRequest = (rawBody?: string) => ({
    rawBody: rawBody ? Buffer.from(rawBody) : undefined,
  });

  beforeEach(async () => {
    jest.clearAllMocks();

    // Get the mock webhook receiver instance
    webhookReceiverMock = {
      receive: jest.fn().mockResolvedValue(true),
    };
    (WebhookReceiver as jest.Mock).mockImplementation(
      () => webhookReceiverMock,
    );

    const { unit, unitRef } = await TestBed.solitary(LivekitWebhookController)
      .mock(ConfigService)
      .final({
        get: jest.fn().mockImplementation((key: string) => {
          const config: Record<string, string> = {
            LIVEKIT_API_KEY: 'test-api-key',
            LIVEKIT_API_SECRET: 'test-api-secret',
          };
          return config[key];
        }),
      })
      .compile();

    controller = unit;
    livekitService = unitRef.get(LivekitService);
    livekitAccessService = unitRef.get(LivekitAccessService);
    voicePresenceService = unitRef.get(VoicePresenceService);
    channelAccessService = unitRef.get(ChannelAccessService);
    livekitAccessService.checkJoin.mockResolvedValue(null);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(controller).toBeDefined();
  });

  describe('constructor', () => {
    it('should initialize WebhookReceiver with API credentials', () => {
      expect(WebhookReceiver).toHaveBeenCalledWith(
        'test-api-key',
        'test-api-secret',
      );
    });

    it('should use fallback values when credentials are not set', async () => {
      await TestBed.solitary(LivekitWebhookController)
        .mock(ConfigService)
        .final({
          get: jest.fn().mockReturnValue(undefined),
        })
        .compile();

      expect(WebhookReceiver).toHaveBeenCalledWith('unused', 'unused');
    });
  });

  describe('handleWebhook', () => {
    describe('signature verification', () => {
      it('should verify webhook signature when credentials are configured', async () => {
        const rawBody = JSON.stringify({
          event: LiveKitWebhookEvent.ROOM_STARTED,
        });
        const req = createMockRequest(rawBody);
        const authorization = 'Bearer valid-signature';
        const body: LiveKitWebhookDto = {
          event: LiveKitWebhookEvent.ROOM_STARTED,
        };

        webhookReceiverMock.receive.mockResolvedValue(true);

        await controller.handleWebhook(req as any, authorization, body);

        expect(webhookReceiverMock.receive).toHaveBeenCalledWith(
          rawBody,
          authorization,
        );
      });

      it('should throw BadRequestException when signature is invalid', async () => {
        const req = createMockRequest('{"event":"room_started"}');
        const authorization = 'Bearer invalid-signature';
        const body: LiveKitWebhookDto = {
          event: LiveKitWebhookEvent.ROOM_STARTED,
        };

        webhookReceiverMock.receive.mockResolvedValue(false);

        await expect(
          controller.handleWebhook(req as any, authorization, body),
        ).rejects.toThrow(BadRequestException);
        await expect(
          controller.handleWebhook(req as any, authorization, body),
        ).rejects.toThrow('Invalid webhook signature');
      });

      it('should throw BadRequestException when signature verification throws an error', async () => {
        const req = createMockRequest('{"event":"room_started"}');
        const authorization = 'Bearer malformed';
        const body: LiveKitWebhookDto = {
          event: LiveKitWebhookEvent.ROOM_STARTED,
        };

        webhookReceiverMock.receive.mockRejectedValue(
          new Error('Malformed signature'),
        );

        await expect(
          controller.handleWebhook(req as any, authorization, body),
        ).rejects.toThrow(BadRequestException);
        await expect(
          controller.handleWebhook(req as any, authorization, body),
        ).rejects.toThrow('Webhook verification failed');
      });

      it('should throw ForbiddenException when credentials are not configured', async () => {
        // Recreate controller without credentials
        const { unit: controllerWithoutCreds } = await TestBed.solitary(
          LivekitWebhookController,
        )
          .mock(ConfigService)
          .final({
            get: jest.fn().mockReturnValue(undefined),
          })
          .compile();

        const req = createMockRequest();
        const body: LiveKitWebhookDto = {
          event: LiveKitWebhookEvent.ROOM_STARTED,
        };

        await expect(
          controllerWithoutCreds.handleWebhook(req as any, '', body),
        ).rejects.toThrow(ForbiddenException);
        await expect(
          controllerWithoutCreds.handleWebhook(req as any, '', body),
        ).rejects.toThrow(
          'Webhook verification not configured - LIVEKIT_API_KEY and LIVEKIT_API_SECRET required',
        );
        // Should not call receive when credentials are missing
        expect(webhookReceiverMock.receive).not.toHaveBeenCalled();
      });

      it('should use JSON.stringify when rawBody is not available', async () => {
        const req = { rawBody: undefined }; // No raw body
        const authorization = 'Bearer signature';
        const body: LiveKitWebhookDto = {
          event: LiveKitWebhookEvent.ROOM_STARTED,
        };

        webhookReceiverMock.receive.mockResolvedValue(true);

        await controller.handleWebhook(req as any, authorization, body);

        // Should fall back to JSON.stringify(body)
        expect(webhookReceiverMock.receive).toHaveBeenCalledWith(
          JSON.stringify(body),
          authorization,
        );
      });
    });

    it('should return success for a room webhook', async () => {
      const req = createMockRequest('{}');
      const body: LiveKitWebhookDto = {
        event: LiveKitWebhookEvent.ROOM_STARTED,
      };

      webhookReceiverMock.receive.mockResolvedValue(true);

      const result = await controller.handleWebhook(
        req as RawBodyRequest<Request>,
        'Bearer token',
        body,
      );

      expect(result).toEqual({ success: true });
    });
  });

  describe('participant_joined access check', () => {
    const attributes = { 'semaphore.issuedAt': '123.sig' };

    const joined = (identity = 'user-1', kind = 0) => {
      const body = {
        event: LiveKitWebhookEvent.PARTICIPANT_JOINED,
        room: { name: 'room-1' },
        participant: { identity, name: 'User' },
      } as LiveKitWebhookDto;
      // The verified event (what WebhookReceiver.receive returns) carries
      // the participant's kind and attributes
      webhookReceiverMock.receive.mockResolvedValue({
        event: 'participant_joined',
        room: { name: 'room-1' },
        participant: { identity, kind, attributes },
      });
      return controller.handleWebhook(
        createMockRequest(JSON.stringify(body)) as any,
        'Bearer token',
        body,
      );
    };

    it('registers presence for a normal user', async () => {
      await expect(joined()).resolves.toEqual({ success: true });

      expect(livekitAccessService.checkJoin).toHaveBeenCalledWith(
        'user-1',
        attributes,
      );
      expect(livekitService.removeParticipant).not.toHaveBeenCalled();
      expect(
        voicePresenceService.handleWebhookParticipantJoined,
      ).toHaveBeenCalledWith('room-1', 'user-1', undefined, undefined, false);
    });

    it('tells presence that the app shows the notice of replay voices', async () => {
      const body = {
        event: LiveKitWebhookEvent.PARTICIPANT_JOINED,
        room: { name: 'room-1' },
        participant: { identity: 'user-1', name: 'User' },
      } as LiveKitWebhookDto;
      webhookReceiverMock.receive.mockResolvedValue({
        event: 'participant_joined',
        room: { name: 'room-1' },
        participant: {
          identity: 'user-1',
          kind: 0,
          attributes: { 'semaphore.replayNotice': '1' },
        },
      });

      await controller.handleWebhook(
        createMockRequest(JSON.stringify(body)) as RawBodyRequest<Request>,
        'Bearer token',
        body,
      );

      expect(
        voicePresenceService.handleWebhookParticipantJoined,
      ).toHaveBeenCalledWith('room-1', 'user-1', undefined, undefined, true);
    });

    it('passes the participant sid through to presence', async () => {
      const body = {
        event: LiveKitWebhookEvent.PARTICIPANT_JOINED,
        room: { name: 'room-1' },
        participant: { identity: 'user-1', name: 'User', sid: 'LK_1' },
      } as LiveKitWebhookDto;
      webhookReceiverMock.receive.mockResolvedValue({
        event: 'participant_joined',
        room: { name: 'room-1' },
        participant: { identity: 'user-1', kind: 0, attributes },
      });

      await controller.handleWebhook(
        createMockRequest(JSON.stringify(body)) as RawBodyRequest<Request>,
        'Bearer token',
        body,
      );

      expect(
        voicePresenceService.handleWebhookParticipantJoined,
      ).toHaveBeenCalledWith('room-1', 'user-1', undefined, 'LK_1', false);
    });

    it.each([
      'USER_BANNED',
      'USER_DELETED',
      'TOKEN_REVOKED',
      'SESSION_REVOKED',
    ] as const)(
      'removes the participant and skips presence (%s)',
      async (denial) => {
        livekitAccessService.checkJoin.mockResolvedValue(denial);

        await expect(joined()).resolves.toEqual({ success: true });

        expect(livekitService.removeParticipant).toHaveBeenCalledWith(
          'room-1',
          'user-1',
        );
        expect(
          voicePresenceService.handleWebhookParticipantJoined,
        ).not.toHaveBeenCalled();
      },
    );

    it.each([
      ['ingress', 1],
      ['egress', 2],
    ])("leaves LiveKit's own %s participants alone", async (_kind, kind) => {
      await joined('EG_abc', kind);

      expect(livekitAccessService.checkJoin).not.toHaveBeenCalled();
      expect(livekitService.removeParticipant).not.toHaveBeenCalled();
    });

    describe('the replay recorder', () => {
      const recorderJoined = (permission: Record<string, boolean>) => {
        const identity = 'replay-recorder-session-1';
        const body = {
          event: LiveKitWebhookEvent.PARTICIPANT_JOINED,
          room: { name: 'room-1' },
          participant: { identity, name: identity },
        } as LiveKitWebhookDto;
        webhookReceiverMock.receive.mockResolvedValue({
          event: 'participant_joined',
          room: { name: 'room-1' },
          participant: { identity, kind: 0, permission },
        });
        return controller.handleWebhook(
          createMockRequest(JSON.stringify(body)) as any,
          'Bearer token',
          body,
        );
      };

      it('gets no presence and no access check when it has the recorder grant', async () => {
        await expect(
          recorderJoined({
            hidden: true,
            canSubscribe: true,
            canPublish: false,
            canPublishData: false,
          }),
        ).resolves.toEqual({ success: true });

        expect(livekitAccessService.checkJoin).not.toHaveBeenCalled();
        expect(livekitService.removeParticipant).not.toHaveBeenCalled();
        expect(
          voicePresenceService.handleWebhookParticipantJoined,
        ).not.toHaveBeenCalled();
      });

      it.each([
        ['can publish', { hidden: true, canPublish: true }],
        ['can publish data', { hidden: true, canPublishData: true }],
        ['is visible', { hidden: false }],
        ['has no permission info', {}],
      ])(
        'removes a participant with the recorder identity that %s',
        async (_what, permission) => {
          await recorderJoined(permission);

          expect(livekitService.removeParticipant).toHaveBeenCalledWith(
            'room-1',
            'replay-recorder-session-1',
          );
          expect(
            voicePresenceService.handleWebhookParticipantJoined,
          ).not.toHaveBeenCalled();
        },
      );

      it('skips presence when it leaves', async () => {
        const body = {
          event: LiveKitWebhookEvent.PARTICIPANT_LEFT,
          room: { name: 'room-1' },
          participant: { identity: 'replay-recorder-session-1' },
        } as LiveKitWebhookDto;
        await controller.handleWebhook(
          createMockRequest(JSON.stringify(body)) as any,
          'Bearer token',
          body,
        );
        expect(
          voicePresenceService.handleWebhookParticipantLeft,
        ).not.toHaveBeenCalled();
      });
    });

    describe('clamps a stale token to current voice permissions', () => {
      it('timed out since the token was issued: listen-only right away', async () => {
        channelAccessService.channelCapabilities.mockResolvedValue({
          channelId: 'room-1',
          view: true,
          post: true,
          attach: true,
          react: true,
          threadReply: true,
          connect: true,
          speak: false,
          video: false,
          share: false,
          managePermissions: false,
          pin: false,
          deleteAny: false,
          seeRemoved: false,
          timedOutUntil: null,
          postingRoleNames: [],
          restricted: false,
        });
        await joined();
        expect(livekitService.updatePublishPermissions).toHaveBeenCalledWith(
          'room-1',
          'user-1',
          { canPublish: false },
        );
        // presence still registers (they can listen)
        expect(
          voicePresenceService.handleWebhookParticipantJoined,
        ).toHaveBeenCalled();
      });

      it('a partial grant is narrowed to the allowed sources', async () => {
        channelAccessService.channelCapabilities.mockResolvedValue({
          channelId: 'room-1',
          view: true,
          post: true,
          attach: true,
          react: true,
          threadReply: true,
          connect: true,
          speak: true,
          video: false,
          share: false,
          managePermissions: false,
          pin: false,
          deleteAny: false,
          seeRemoved: false,
          timedOutUntil: null,
          postingRoleNames: [],
          restricted: false,
        });
        await joined();
        expect(livekitService.updatePublishPermissions).toHaveBeenCalledWith(
          'room-1',
          'user-1',
          {
            canPublish: true,
            // TrackSource.MICROPHONE and UNKNOWN (the soundboard's source)
            canPublishSources: [2, 0],
          },
        );
      });

      it('a full grant changes nothing', async () => {
        channelAccessService.channelCapabilities.mockResolvedValue({
          channelId: 'room-1',
          view: true,
          post: true,
          attach: true,
          react: true,
          threadReply: true,
          connect: true,
          speak: true,
          video: true,
          share: true,
          managePermissions: false,
          pin: false,
          deleteAny: false,
          seeRemoved: false,
          timedOutUntil: null,
          postingRoleNames: [],
          restricted: false,
        });
        await joined();
        expect(livekitService.updatePublishPermissions).not.toHaveBeenCalled();
      });

      it('skips DM rooms (no channel)', async () => {
        channelAccessService.channelCapabilities.mockResolvedValue(null);
        await joined();
        expect(livekitService.updatePublishPermissions).not.toHaveBeenCalled();
      });

      it("skips LiveKit's own egress participants", async () => {
        await joined('EG_abc', 2);
        expect(channelAccessService.channelCapabilities).not.toHaveBeenCalled();
      });

      it('skips removed (revoked) participants', async () => {
        livekitAccessService.checkJoin.mockResolvedValue('USER_BANNED');
        await joined();
        expect(channelAccessService.channelCapabilities).not.toHaveBeenCalled();
      });
    });

    it('acknowledges and registers presence when removing a revoked participant fails', async () => {
      livekitAccessService.checkJoin.mockResolvedValue('USER_BANNED');
      livekitService.removeParticipant.mockRejectedValue(
        new Error(
          'LiveKit request timed out after 5000ms: removeParticipant room-1/user-1',
        ),
      );

      await expect(joined()).resolves.toEqual({ success: true });

      // A failed removal still denies presence to the revoked participant
      expect(
        voicePresenceService.handleWebhookParticipantJoined,
      ).not.toHaveBeenCalled();
    });

    it('acknowledges and registers presence when clamping permissions fails', async () => {
      channelAccessService.channelCapabilities.mockResolvedValue({
        channelId: 'room-1',
        view: true,
        post: true,
        attach: true,
        react: true,
        threadReply: true,
        connect: true,
        speak: false,
        video: false,
        share: false,
        managePermissions: false,
        pin: false,
        deleteAny: false,
        seeRemoved: false,
        timedOutUntil: null,
        postingRoleNames: [],
        restricted: false,
      });
      livekitService.updatePublishPermissions.mockRejectedValue(
        new Error(
          'LiveKit request timed out after 5000ms: updateParticipant room-1/user-1',
        ),
      );

      await expect(joined()).resolves.toEqual({ success: true });

      expect(
        voicePresenceService.handleWebhookParticipantJoined,
      ).toHaveBeenCalledWith('room-1', 'user-1', undefined, undefined, false);
    });

    it('does not check other events', async () => {
      const body = {
        event: LiveKitWebhookEvent.PARTICIPANT_LEFT,
        room: { name: 'room-1' },
        participant: { identity: 'user-1', sid: 'LK_left' },
      } as LiveKitWebhookDto;
      webhookReceiverMock.receive.mockResolvedValue({
        event: 'participant_left',
      });

      await controller.handleWebhook(
        createMockRequest('{}') as RawBodyRequest<Request>,
        'Bearer token',
        body,
      );

      expect(livekitAccessService.checkJoin).not.toHaveBeenCalled();
      expect(
        voicePresenceService.handleWebhookParticipantLeft,
      ).toHaveBeenCalledWith('room-1', 'user-1', 'LK_left');
    });
  });
});
