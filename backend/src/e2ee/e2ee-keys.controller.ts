import {
  BadRequestException,
  Body,
  Controller,
  Delete,
  Get,
  HttpCode,
  HttpStatus,
  Param,
  Post,
  Put,
  Query,
  Req,
  UseGuards,
} from '@nestjs/common';
import { ApiNoContentResponse, ApiOkResponse } from '@nestjs/swagger';
import { Throttle } from '@nestjs/throttler';
import { ErrorCode } from '@semaphore-chat/shared';
import { AuthenticatedRequest } from '@/types';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { SessionId } from '@/auth/session-id.decorator';
import {
  DeleteEeSealQueryDto,
  EeHandoverDto,
  EeKeyDto,
  EeKeyHeaderDto,
  EeKeySealResultDto,
  EeKeyStoredDto,
  GetEeKeysQueryDto,
  GetEeMissingKeysQueryDto,
  PostEeKeyDto,
  PostEeKeySealsDto,
  PutEeHandoverDto,
} from './e2ee-keys.dto';
import { E2eeKeysService } from './e2ee-keys.service';
import { E2eeOnGuard } from './e2ee.guard';

const READ_LIMIT = { long: { limit: 120, ttl: 60000 } };
const WRITE_LIMIT = {
  short: { limit: 4, ttl: 1000 },
  long: { limit: 10, ttl: 60000 },
};

/** Encrypted DMs: sending keys, their seals and handover notes. */
@Controller('e2ee')
@UseGuards(E2eeOnGuard)
export class E2eeKeysController {
  constructor(private readonly e2eeKeysService: E2eeKeysService) {}

  private session(sessionId?: string): string {
    if (!sessionId) {
      throw new BadRequestException('Could not determine current session', {
        description: 'Bad Request',
        errorCode: ErrorCode.CURRENT_SESSION_UNKNOWN,
      });
    }
    return sessionId;
  }

  @Post('keys')
  @HttpCode(HttpStatus.OK)
  @Throttle(WRITE_LIMIT)
  @ApiOkResponse({ type: EeKeyStoredDto })
  @CheckedElsewhere('the caller’s own device and DM; checked in the service')
  async postKeys(
    @Req() req: AuthenticatedRequest,
    @SessionId() sessionId: string | undefined,
    @Body() dto: PostEeKeyDto,
  ): Promise<EeKeyStoredDto> {
    return this.e2eeKeysService.postKeys(
      req.user.id,
      this.session(sessionId),
      dto,
    );
  }

  @Get('keys/missing')
  @Throttle(READ_LIMIT)
  @ApiOkResponse({ type: [EeKeyHeaderDto] })
  @CheckedElsewhere(
    'own devices and DMs the caller is a member of; checked in the service',
  )
  async getMissingKeys(
    @Req() req: AuthenticatedRequest,
    @Query() query: GetEeMissingKeysQueryDto,
  ): Promise<EeKeyHeaderDto[]> {
    return this.e2eeKeysService.getMissingKeys(req.user.id, query);
  }

  @Get('keys')
  @Throttle(READ_LIMIT)
  @ApiOkResponse({ type: [EeKeyDto] })
  @CheckedElsewhere(
    'only keys of DMs the caller is a member of; checked in the service',
  )
  async getKeys(
    @Req() req: AuthenticatedRequest,
    @Query() query: GetEeKeysQueryDto,
  ): Promise<EeKeyDto[]> {
    return this.e2eeKeysService.getKeys(req.user.id, query.refs);
  }

  @Post('keys/seals')
  @HttpCode(HttpStatus.OK)
  @Throttle(WRITE_LIMIT)
  @ApiOkResponse({ type: [EeKeySealResultDto] })
  @CheckedElsewhere(
    'own devices and keys of the caller’s DMs; checked in the service',
  )
  async postSeals(
    @Req() req: AuthenticatedRequest,
    @SessionId() sessionId: string | undefined,
    @Body() dto: PostEeKeySealsDto,
  ): Promise<EeKeySealResultDto[]> {
    return this.e2eeKeysService.postSeals(
      req.user.id,
      this.session(sessionId),
      dto,
    );
  }

  @Delete('keys/seals/:keyRef')
  @HttpCode(HttpStatus.NO_CONTENT)
  @Throttle(WRITE_LIMIT)
  @ApiNoContentResponse()
  @CheckedElsewhere('own current session device only; checked in the service')
  async deleteSeal(
    @Req() req: AuthenticatedRequest,
    @SessionId() sessionId: string | undefined,
    @Param('keyRef') keyRef: string,
    @Query() query: DeleteEeSealQueryDto,
  ): Promise<void> {
    await this.e2eeKeysService.deleteSeal(
      req.user.id,
      this.session(sessionId),
      keyRef,
      query.device,
    );
  }

  @Put('handover/:deviceId')
  @HttpCode(HttpStatus.OK)
  @Throttle(WRITE_LIMIT)
  @ApiOkResponse({ type: EeHandoverDto })
  @CheckedElsewhere(
    'own device list and current session device only; checked in the service',
  )
  async putHandover(
    @Req() req: AuthenticatedRequest,
    @SessionId() sessionId: string | undefined,
    @Param('deviceId') deviceId: string,
    @Body() dto: PutEeHandoverDto,
  ): Promise<EeHandoverDto> {
    return this.e2eeKeysService.putHandover(
      req.user.id,
      this.session(sessionId),
      deviceId,
      dto,
    );
  }

  @Get('handover/:deviceId')
  @Throttle(READ_LIMIT)
  @ApiOkResponse({ type: EeHandoverDto })
  @CheckedElsewhere('own current session device only; checked in the service')
  async getHandover(
    @Req() req: AuthenticatedRequest,
    @SessionId() sessionId: string | undefined,
    @Param('deviceId') deviceId: string,
  ): Promise<EeHandoverDto> {
    return this.e2eeKeysService.getHandover(
      req.user.id,
      this.session(sessionId),
      deviceId,
    );
  }
}
