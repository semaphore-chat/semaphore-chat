import {
  BadRequestException,
  Body,
  Controller,
  Get,
  HttpCode,
  HttpStatus,
  Param,
  ParseUUIDPipe,
  Post,
  Query,
  Req,
  UseGuards,
} from '@nestjs/common';
import { JwtService } from '@nestjs/jwt';
import { ApiOkResponse, ApiOperation } from '@nestjs/swagger';
import { Throttle } from '@nestjs/throttler';
import { ErrorCode } from '@semaphore-chat/shared';
import { AuthenticatedRequest } from '@/types';
import { bearerSession } from '@/auth/bearer-session';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { SessionId } from '@/auth/session-id.decorator';
import {
  AddEeListEntriesDto,
  CreateEeListDto,
  EeDeviceDto,
  EeDeviceListDto,
  EeListHeadDto,
  EeMeResponseDto,
  GetEeListsQueryDto,
  RegisterEeDeviceDto,
} from './e2ee.dto';
import { E2eeOnGuard } from './e2ee.guard';
import { E2eeService } from './e2ee.service';

const READ_LIMIT = { long: { limit: 120, ttl: 60000 } };
const WRITE_LIMIT = {
  short: { limit: 4, ttl: 1000 },
  long: { limit: 10, ttl: 60000 },
};
const NEW_LIST_LIMIT = {
  short: { limit: 2, ttl: 1000 },
  long: { limit: 10, ttl: 60000 },
};

/** Encrypted DMs: own devices and their signed device lists. */
@Controller('e2ee')
@UseGuards(E2eeOnGuard)
export class E2eeController {
  constructor(
    private readonly e2eeService: E2eeService,
    private readonly jwtService: JwtService,
  ) {}

  @Get('me')
  @Throttle(READ_LIMIT)
  @ApiOkResponse({ type: EeMeResponseDto })
  @CheckedElsewhere('own lists and own devices only')
  async getMe(
    @Req() req: AuthenticatedRequest,
    @SessionId() sessionId?: string,
  ): Promise<EeMeResponseDto> {
    return this.e2eeService.getMe(req.user.id, sessionId);
  }

  @Post('devices')
  @HttpCode(HttpStatus.OK)
  @Throttle(WRITE_LIMIT)
  @ApiOkResponse({ type: EeDeviceDto })
  @CheckedElsewhere('registers only the caller’s own device')
  async registerDevice(
    @Req() req: AuthenticatedRequest,
    @SessionId() sessionId: string | undefined,
    @Body() dto: RegisterEeDeviceDto,
  ): Promise<EeDeviceDto> {
    if (!sessionId) {
      throw new BadRequestException('Could not determine current session', {
        description: 'Bad Request',
        errorCode: ErrorCode.CURRENT_SESSION_UNKNOWN,
      });
    }
    return this.e2eeService.registerDevice(req.user.id, sessionId, dto);
  }

  @Post('lists')
  @HttpCode(HttpStatus.OK)
  @Throttle(NEW_LIST_LIMIT)
  @ApiOperation({
    summary: 'Store a whole signed device list',
    description:
      'A list with an older generation than the newest is stored, or makes the stored one longer, only for a session with an app device on the newest list; any other session gets 409 CONFLICT with the newest head. It needs no password and changes no device or session. 409 E2EE_LISTS_FULL when the person has too many lists or list bytes.',
  })
  @ApiOkResponse({ type: EeListHeadDto })
  @CheckedElsewhere(
    'own list only; a higher generation proves the caller’s identity',
  )
  async createList(
    @Req() req: AuthenticatedRequest,
    @Body() dto: CreateEeListDto,
  ): Promise<EeListHeadDto> {
    const claims = bearerSession(
      req,
      this.jwtService,
      'Changing a device list needs the Authorization header',
    );
    return this.e2eeService.createList(req.user.id, claims.sid, dto);
  }

  @Get('lists')
  @Throttle(READ_LIMIT)
  @ApiOkResponse({ type: [EeDeviceListDto] })
  @CheckedElsewhere(
    'only the caller’s and DM-sharing people’s lists; checked in the service',
  )
  async getLists(
    @Req() req: AuthenticatedRequest,
    @Query() query: GetEeListsQueryDto,
  ): Promise<EeDeviceListDto[]> {
    return this.e2eeService.getLists(req.user.id, query.userIds);
  }

  @Post('lists/:userId/entries')
  @HttpCode(HttpStatus.OK)
  @Throttle(WRITE_LIMIT)
  @ApiOkResponse({ type: EeListHeadDto })
  @CheckedElsewhere(
    'owner or someone sharing a DM with :userId; checked in the service',
  )
  async addEntries(
    @Req() req: AuthenticatedRequest,
    @Param('userId', ParseUUIDPipe) userId: string,
    @Body() dto: AddEeListEntriesDto,
  ): Promise<EeListHeadDto> {
    return this.e2eeService.addEntries(req.user.id, userId, dto);
  }
}
