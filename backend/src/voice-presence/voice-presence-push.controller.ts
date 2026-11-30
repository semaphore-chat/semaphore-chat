import {
  Body,
  Controller,
  HttpCode,
  Post,
  UnauthorizedException,
} from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { Public } from '@/auth/public.decorator';
import { SuccessMessageDto } from '@/common/dto/common-response.dto';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { VoicePresenceService } from './voice-presence.service';
import { PushDeclineDmCallDto } from './dto/push-decline-dm-call.dto';

/**
 * Endpoints hit by the service worker's DM call push buttons.
 *
 * Unauthenticated on purpose (the service worker stores no JWT): the signed
 * `token` from the ring push IS the auth. It is scoped to one user, one DM
 * and one call (the call's id, which a new call replaces), and lives 60 s.
 */
@Controller('voice-presence/push')
@Public()
export class VoicePresencePushController {
  constructor(
    private readonly voicePresenceService: VoicePresenceService,
    private readonly pushNotificationsService: PushNotificationsService,
  ) {}

  /**
   * Decline a ringing DM call from a push notification's Decline button.
   * POST /voice-presence/push/decline
   */
  @Post('decline')
  @HttpCode(200)
  @ApiOkResponse({ type: SuccessMessageDto })
  async declineDmCall(
    @Body() dto: PushDeclineDmCallDto,
  ): Promise<SuccessMessageDto> {
    const claims = this.pushNotificationsService.verifyDmDeclineToken(
      dto.token,
    );
    if (!claims) {
      throw new UnauthorizedException('Invalid or expired decline token');
    }
    const callId = await this.voicePresenceService.getDmCallId(
      claims.dmGroupId,
    );
    if (callId !== claims.callId) {
      throw new UnauthorizedException('That call is no longer ringing');
    }

    // Still checks membership, that the call is running and that the user
    // is not in it; a repeat is idempotent.
    await this.voicePresenceService.declineDmVoiceCall(
      claims.dmGroupId,
      claims.userId,
    );

    return { success: true, message: 'Call declined' };
  }
}
