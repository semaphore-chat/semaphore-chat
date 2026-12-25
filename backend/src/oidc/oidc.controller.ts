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
import { JwtService } from '@nestjs/jwt';
import { ApiFoundResponse, ApiOkResponse } from '@nestjs/swagger';
import { Throttle } from '@nestjs/throttler';
import type { Request, Response } from 'express';
import { bearerSession } from '@/auth/bearer-session';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { LoginResponseDto } from '@/auth/dto/auth-response.dto';
import { Public } from '@/auth/public.decorator';
import { SignInClient } from '@/auth/client-type.util';
import {
  getDeviceInfo,
  respondWithNewSession,
} from '@/auth/session-response';
import { AuthenticatedRequest } from '@/types';
import {
  AuthMethodsResponseDto,
  OidcStartLinkedRequestDto,
  OidcUnlinkRequestDto,
} from './dto/oidc-link.dto';
import {
  OidcCreateAccountRequestDto,
  OidcFlowRequestDto,
  OidcLinkExistingRequestDto,
  OidcResolveResponseDto,
  OidcStartRequestDto,
  OidcStartResponseDto,
} from './dto/oidc-sign-in.dto';
import { flowCookie, OIDC_FLOW_TTL_SECONDS } from './oidc-flow.store';
import { OidcLinkService } from './oidc-link.service';
import { Attempt, Cookies, OidcSignInService } from './oidc-sign-in.service';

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

/**
 * Only the web app in a browser uses these routes (an app signs in with
 * POST /auth/desktop/token), so the refresh token is always a cookie,
 * whatever client type the request names: page script never reads it.
 */
const BROWSER: SignInClient = { clientType: 'web', tokenDelivery: 'cookie' };

const cookiesOf = (req: Request) => (req.cookies ?? {}) as Cookies;

function setFlowCookie(res: Response, attempt: Attempt) {
  const { name, options } = flowCookie(attempt.flow, attempt.redirectUri);
  res.cookie(name, attempt.secret, {
    ...options,
    maxAge: OIDC_FLOW_TTL_SECONDS * 1000,
  });
  return { url: attempt.url, flow: attempt.flow };
}

function clearFlowCookie(res: Response, flow: string, redirectUri: string) {
  const { name, options } = flowCookie(flow, redirectUri);
  res.clearCookie(name, options);
}

/** Signing in with the provider, from the web app in a browser. */
@Controller('auth/oidc')
export class OidcController {
  constructor(
    private readonly signIns: OidcSignInService,
    private readonly links: OidcLinkService,
    private readonly jwtService: JwtService,
  ) {}

  /** The signed-in account and session, from the Authorization header. */
  private session(req: AuthenticatedRequest) {
    const { sid } = bearerSession(
      req,
      this.jwtService,
      'This needs the Authorization header',
    );
    return { userId: req.user.id, sessionId: sid };
  }

  @Public()
  @Throttle(VISIT_LIMIT)
  @Post('start')
  @HttpCode(HttpStatus.OK)
  @ApiOkResponse({ type: OidcStartResponseDto })
  async start(
    @Body() dto: OidcStartRequestDto,
    @Res({ passthrough: true }) res: Response,
  ): Promise<OidcStartResponseDto> {
    return setFlowCookie(
      res,
      await this.signIns.start({ codeChallenge: dto.codeChallenge }),
    );
  }

  @Throttle(ACCOUNT_LIMIT)
  @Post('start-linked')
  @HttpCode(HttpStatus.OK)
  @CheckedElsewhere('own session, bearer header; linking needs the password')
  @ApiOkResponse({ type: OidcStartResponseDto })
  async startLinked(
    @Req() req: AuthenticatedRequest,
    @Res({ passthrough: true }) res: Response,
    @Body() dto: OidcStartLinkedRequestDto,
  ): Promise<OidcStartResponseDto> {
    return setFlowCookie(res, await this.links.start(this.session(req), dto));
  }

  @Throttle(VISIT_LIMIT)
  @Post('confirm-link')
  @HttpCode(HttpStatus.OK)
  @CheckedElsewhere('the session that started the attempt, and its cookie')
  @ApiOkResponse({ type: AuthMethodsResponseDto })
  async confirmLink(
    @Req() req: AuthenticatedRequest,
    @Res({ passthrough: true }) res: Response,
    @Body() dto: OidcFlowRequestDto,
  ): Promise<AuthMethodsResponseDto> {
    const who = this.session(req);
    const redirectUri = await this.links.confirm(
      dto.flow,
      cookiesOf(req),
      who,
      getDeviceInfo(req, BROWSER.clientType).ipAddress,
    );
    clearFlowCookie(res, dto.flow, redirectUri);
    return this.links.methods(who.userId);
  }

  @Throttle(ACCOUNT_LIMIT)
  @Post('unlink')
  @HttpCode(HttpStatus.OK)
  @CheckedElsewhere('own session, bearer header and password')
  @ApiOkResponse({ type: AuthMethodsResponseDto })
  async unlink(
    @Req() req: AuthenticatedRequest,
    @Body() dto: OidcUnlinkRequestDto,
  ): Promise<AuthMethodsResponseDto> {
    const who = this.session(req);
    await this.links.unlink(who, dto.password);
    return this.links.methods(who.userId);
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
  @ApiOkResponse({ type: OidcResolveResponseDto })
  async resolve(
    @Req() req: Request,
    @Res({ passthrough: true }) res: Response,
    @Body() dto: OidcFlowRequestDto,
  ): Promise<OidcResolveResponseDto> {
    const result = await this.signIns.resolve(
      dto.flow,
      cookiesOf(req),
      getDeviceInfo(req, BROWSER.clientType),
    );
    if (result.status === 'newAccount' || result.status === 'confirmLink') {
      return result;
    }
    clearFlowCookie(res, dto.flow, result.redirectUri);
    if (result.status === 'confirmed') return { status: result.status };
    return {
      status: result.status,
      ...respondWithNewSession(res, BROWSER, result),
    };
  }

  @Public()
  @Throttle(ACCOUNT_LIMIT)
  @Post('create')
  @HttpCode(HttpStatus.OK)
  @ApiOkResponse({ type: LoginResponseDto })
  async create(
    @Req() req: Request,
    @Res({ passthrough: true }) res: Response,
    @Body() dto: OidcCreateAccountRequestDto,
  ): Promise<LoginResponseDto> {
    const result = await this.signIns.create(
      dto.flow,
      cookiesOf(req),
      getDeviceInfo(req, BROWSER.clientType),
      dto.username,
      dto.inviteCode,
    );
    clearFlowCookie(res, dto.flow, result.redirectUri);
    return respondWithNewSession(res, BROWSER, result);
  }

  @Public()
  @Throttle(ACCOUNT_LIMIT)
  @Post('link-existing')
  @HttpCode(HttpStatus.OK)
  @ApiOkResponse({ type: LoginResponseDto })
  async linkExisting(
    @Req() req: Request,
    @Res({ passthrough: true }) res: Response,
    @Body() dto: OidcLinkExistingRequestDto,
  ): Promise<LoginResponseDto> {
    const result = await this.signIns.linkExisting(
      dto.flow,
      cookiesOf(req),
      getDeviceInfo(req, BROWSER.clientType),
      dto.username,
      dto.password,
    );
    clearFlowCookie(res, dto.flow, result.redirectUri);
    return respondWithNewSession(res, BROWSER, result);
  }
}
