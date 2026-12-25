import {
  Body,
  Controller,
  Get,
  HttpCode,
  HttpStatus,
  Post,
  Req,
  Res,
} from '@nestjs/common';
import { ApiFoundResponse, ApiOkResponse } from '@nestjs/swagger';
import { Throttle } from '@nestjs/throttler';
import type { Request, Response } from 'express';
import { ApiClientHeaders } from '@/auth/client-headers.decorator';
import { LoginResponseDto } from '@/auth/dto/auth-response.dto';
import { Public } from '@/auth/public.decorator';
import {
  getDeviceInfo,
  respondWithNewSession,
  signInClient,
} from '@/auth/session-response';
import {
  OidcCreateAccountRequestDto,
  OidcFlowRequestDto,
  OidcLinkExistingRequestDto,
  OidcResolveResponseDto,
  OidcStartRequestDto,
  OidcStartResponseDto,
} from './dto/oidc-sign-in.dto';
import { flowCookie, OIDC_FLOW_TTL_SECONDS } from './oidc-flow.store';
import { Cookies, OidcSignInService } from './oidc-sign-in.service';

/** `start` and `callback`: per address. */
const VISIT_LIMIT = {
  short: { limit: 5, ttl: 1000 },
  long: { limit: 20, ttl: 60000 },
};
/** Making or linking an account, per address. */
const ACCOUNT_LIMIT = {
  short: { limit: 3, ttl: 1000 },
  long: { limit: 10, ttl: 60000 },
};

const cookiesOf = (req: Request) => (req.cookies ?? {}) as Cookies;

function clearFlowCookie(res: Response, flow: string, redirectUri: string) {
  const { name, options } = flowCookie(flow, redirectUri);
  res.clearCookie(name, options);
}

/** Signing in with the provider, from the web app in a browser. */
@Controller('auth/oidc')
export class OidcController {
  constructor(private readonly signIns: OidcSignInService) {}

  @Public()
  @Throttle(VISIT_LIMIT)
  @Post('start')
  @HttpCode(HttpStatus.OK)
  @ApiOkResponse({ type: OidcStartResponseDto })
  async start(
    @Body() dto: OidcStartRequestDto,
    @Res({ passthrough: true }) res: Response,
  ): Promise<OidcStartResponseDto> {
    const { url, flow, secret, redirectUri } = await this.signIns.start(
      dto.codeChallenge,
    );
    const { name, options } = flowCookie(flow, redirectUri);
    res.cookie(name, secret, {
      ...options,
      maxAge: OIDC_FLOW_TTL_SECONDS * 1000,
    });
    return { url, flow };
  }

  @Public()
  @Throttle(VISIT_LIMIT)
  @Get('callback')
  @ApiFoundResponse({
    description:
      "The provider's redirect: always to the web app's /#/oidc, with `flow` or `error`.",
  })
  async callback(@Req() req: Request, @Res() res: Response): Promise<void> {
    const query = req.originalUrl.split('?').slice(1).join('?');
    const { location } = await this.signIns.callback(query, cookiesOf(req));
    res.setHeader('Cache-Control', 'no-store');
    res.setHeader('Referrer-Policy', 'no-referrer');
    res.redirect(HttpStatus.FOUND, location);
  }

  @Public()
  @Throttle(VISIT_LIMIT)
  @Post('resolve')
  @HttpCode(HttpStatus.OK)
  @ApiClientHeaders()
  @ApiOkResponse({ type: OidcResolveResponseDto })
  async resolve(
    @Req() req: Request,
    @Res({ passthrough: true }) res: Response,
    @Body() dto: OidcFlowRequestDto,
  ): Promise<OidcResolveResponseDto> {
    const client = signInClient(req);
    const result = await this.signIns.resolve(
      dto.flow,
      cookiesOf(req),
      getDeviceInfo(req, client.clientType),
    );
    if (result.status !== 'signedIn') return result;
    clearFlowCookie(res, dto.flow, result.redirectUri);
    return {
      status: result.status,
      ...respondWithNewSession(res, client, result),
    };
  }

  @Public()
  @Throttle(ACCOUNT_LIMIT)
  @Post('create')
  @HttpCode(HttpStatus.OK)
  @ApiClientHeaders()
  @ApiOkResponse({ type: LoginResponseDto })
  async create(
    @Req() req: Request,
    @Res({ passthrough: true }) res: Response,
    @Body() dto: OidcCreateAccountRequestDto,
  ): Promise<LoginResponseDto> {
    const client = signInClient(req);
    const result = await this.signIns.create(
      dto.flow,
      cookiesOf(req),
      getDeviceInfo(req, client.clientType),
      dto.username,
      dto.inviteCode,
    );
    clearFlowCookie(res, dto.flow, result.redirectUri);
    return respondWithNewSession(res, client, result);
  }

  @Public()
  @Throttle(ACCOUNT_LIMIT)
  @Post('link-existing')
  @HttpCode(HttpStatus.OK)
  @ApiClientHeaders()
  @ApiOkResponse({ type: LoginResponseDto })
  async linkExisting(
    @Req() req: Request,
    @Res({ passthrough: true }) res: Response,
    @Body() dto: OidcLinkExistingRequestDto,
  ): Promise<LoginResponseDto> {
    const client = signInClient(req);
    const result = await this.signIns.linkExisting(
      dto.flow,
      cookiesOf(req),
      getDeviceInfo(req, client.clientType),
      dto.username,
      dto.password,
    );
    clearFlowCookie(res, dto.flow, result.redirectUri);
    return respondWithNewSession(res, client, result);
  }
}
