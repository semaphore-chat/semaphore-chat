import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { UnauthorizedException } from '@nestjs/common';
import { VoicePresencePushController } from './voice-presence-push.controller';
import { VoicePresenceService } from './voice-presence.service';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { IS_PUBLIC_KEY } from '@/auth/public.decorator';

describe('VoicePresencePushController', () => {
  let controller: VoicePresencePushController;
  let voice: Mocked<VoicePresenceService>;
  let push: Mocked<PushNotificationsService>;

  const claims = { userId: 'bob', dmGroupId: 'dm-1', callId: 'call-1' };

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(
      VoicePresencePushController,
    ).compile();
    controller = unit;
    voice = unitRef.get(VoicePresenceService);
    push = unitRef.get(PushNotificationsService);
  });

  afterEach(() => jest.clearAllMocks());

  it('is public: the token is the auth (the service worker has no session)', () => {
    expect(
      Reflect.getMetadata(IS_PUBLIC_KEY, VoicePresencePushController),
    ).toBe(true);
  });

  it('declines the call the token names, as the user it names', async () => {
    push.verifyDmDeclineToken.mockReturnValue(claims);
    voice.getDmCallId.mockResolvedValue('call-1');

    await expect(controller.declineDmCall({ token: 't' })).resolves.toEqual({
      success: true,
      message: 'Call declined',
    });
    expect(voice.getDmCallId).toHaveBeenCalledWith('dm-1');
    expect(voice.declineDmVoiceCall).toHaveBeenCalledWith('dm-1', 'bob');
  });

  it('refuses an invalid token', async () => {
    push.verifyDmDeclineToken.mockReturnValue(null);

    await expect(
      controller.declineDmCall({ token: 't' }),
    ).rejects.toBeInstanceOf(UnauthorizedException);
    expect(voice.declineDmVoiceCall).not.toHaveBeenCalled();
  });

  it.each([
    ['a later call', 'call-2'],
    ['no ringing call', null],
  ])('refuses a token for an earlier call when there is %s', async (_l, id) => {
    push.verifyDmDeclineToken.mockReturnValue(claims);
    voice.getDmCallId.mockResolvedValue(id);

    await expect(
      controller.declineDmCall({ token: 't' }),
    ).rejects.toBeInstanceOf(UnauthorizedException);
    expect(voice.declineDmVoiceCall).not.toHaveBeenCalled();
  });
});
