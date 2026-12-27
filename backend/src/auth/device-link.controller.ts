import {
  Body,
  Controller,
  Delete,
  Get,
  HttpCode,
  HttpStatus,
  Param,
  ParseUUIDPipe,
  Post,
  Req,
} from '@nestjs/common';
import { JwtService } from '@nestjs/jwt';
import { ApiBody, ApiNoContentResponse, ApiOkResponse } from '@nestjs/swagger';
import { Throttle } from '@nestjs/throttler';
import type { Request } from 'express';
import { InstanceService } from '@/instance/instance.service';
import { OidcApprovalService } from '@/oidc/oidc-approval.service';
import type { AuthenticatedRequest } from '@/types';
import { AuthService } from './auth.service';
import { bearerSession } from './bearer-session';
import { CheckedElsewhere } from './checked-elsewhere.decorator';
import { ApiClientHeaders } from './client-headers.decorator';
import { DeviceLinkOwner, DeviceLinkService } from './device-link.service';
import {
  ApproveDeviceLinkRequestDto,
  ClaimDeviceLinkRequestDto,
  ClaimDeviceLinkResponseDto,
  DeviceLinkResponseDto,
  PollDeviceLinkRequestDto,
  PollDeviceLinkResponseDto,
  StartDeviceLinkRequestDto,
  StartDeviceLinkResponseDto,
} from './dto/device-link.dto';
import { proveItsYou } from './prove-its-you';
import { Public } from './public.decorator';
import { getDeviceInfo, signInClient } from './session-response';

/** Both sides ask every 2 s, several phones can share one address. */
const POLL_LIMIT = { long: { limit: 120, ttl: 60000 } };
const OWN_SESSION = 'own session and bearer header; only its own code';

/**
 * Signing in with a code a signed-in device shows (DeviceLinkService). The
 * signed-in side needs the access token in the Authorization header, never
 * the cookie alone.
 */
@Controller('auth/device-link')
export class DeviceLinkController {
  constructor(
    private readonly deviceLinkService: DeviceLinkService,
    private readonly authService: AuthService,
    private readonly instanceService: InstanceService,
    private readonly oidcApprovalService: OidcApprovalService,
    private readonly jwtService: JwtService,
  ) {}

  @Throttle({ short: { limit: 2, ttl: 1000 }, long: { limit: 10, ttl: 60000 } })
  @Post()
  @HttpCode(HttpStatus.OK)
  @ApiOkResponse({ type: StartDeviceLinkResponseDto })
  @CheckedElsewhere(
    'own session, bearer header, and password or a new provider sign-in',
  )
  async start(
    @Req() req: AuthenticatedRequest,
    @Body() dto: StartDeviceLinkRequestDto,
  ): Promise<StartDeviceLinkResponseDto> {
    const owner = this.owner(req);
    await this.deviceLinkService.assertOn();
    await proveItsYou(
      {
        authService: this.authService,
        instanceService: this.instanceService,
        oidcApprovalService: this.oidcApprovalService,
      },
      { userId: req.user.id, sessionId: owner.sid },
      {
        password: dto.password,
        oidcFlow: dto.oidcFlow,
        nonce: dto.proofNonce!,
        purpose: 'makeCode',
      },
    );
    return this.deviceLinkService.start(owner);
  }

  @Throttle(POLL_LIMIT)
  @Get(':id')
  @ApiOkResponse({ type: DeviceLinkResponseDto })
  @CheckedElsewhere(OWN_SESSION)
  status(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
  ): Promise<DeviceLinkResponseDto> {
    return this.deviceLinkService.status(id, this.owner(req));
  }

  @Post(':id/approve')
  @HttpCode(HttpStatus.NO_CONTENT)
  @ApiBody({ type: ApproveDeviceLinkRequestDto, required: false })
  @ApiNoContentResponse()
  @CheckedElsewhere(OWN_SESSION)
  approve(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
    @Body() dto: ApproveDeviceLinkRequestDto,
  ): Promise<void> {
    return this.deviceLinkService.approve(
      id,
      this.owner(req),
      dto.approvalNote,
    );
  }

  @Delete(':id')
  @HttpCode(HttpStatus.NO_CONTENT)
  @ApiNoContentResponse()
  @CheckedElsewhere(OWN_SESSION)
  refuse(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
  ): Promise<void> {
    return this.deviceLinkService.refuse(id, this.owner(req));
  }

  @Public()
  @Throttle({ short: { limit: 4, ttl: 1000 }, long: { limit: 10, ttl: 60000 } })
  @Post('claim')
  @HttpCode(HttpStatus.OK)
  @ApiClientHeaders()
  @ApiOkResponse({ type: ClaimDeviceLinkResponseDto })
  claim(
    @Req() req: Request,
    @Body() dto: ClaimDeviceLinkRequestDto,
  ): Promise<ClaimDeviceLinkResponseDto> {
    const { clientType } = signInClient(req);
    return this.deviceLinkService.claim(
      { secret: dto.secret, userCode: dto.userCode },
      dto.codeChallenge,
      { ...getDeviceInfo(req, clientType), clientType },
      dto.deviceNote,
    );
  }

  @Public()
  @Throttle(POLL_LIMIT)
  @Post('poll')
  @HttpCode(HttpStatus.OK)
  @ApiOkResponse({ type: PollDeviceLinkResponseDto })
  poll(
    @Body() dto: PollDeviceLinkRequestDto,
  ): Promise<PollDeviceLinkResponseDto> {
    return this.deviceLinkService.poll(dto.code, dto.codeVerifier);
  }

  private owner(req: AuthenticatedRequest): DeviceLinkOwner {
    return bearerSession(
      req,
      this.jwtService,
      'Signing in a device needs the Authorization header',
    );
  }
}
