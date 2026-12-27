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
  Req,
  UseGuards,
} from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { Throttle } from '@nestjs/throttler';
import { ErrorCode } from '@semaphore-chat/shared';
import { AuthenticatedRequest } from '@/types';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { SessionId } from '@/auth/session-id.decorator';
import { DmEncryptionDto, PostDmEncryptionDto } from './e2ee-records.dto';
import { E2eeRecordsService } from './e2ee-records.service';
import { E2eeOnGuard } from './e2ee.guard';

const READ_LIMIT = { long: { limit: 120, ttl: 60000 } };
const WRITE_LIMIT = {
  short: { limit: 4, ttl: 1000 },
  long: { limit: 10, ttl: 60000 },
};

/** Encrypted DMs: the records that a chat was switched on or off. */
@Controller('direct-messages/:id/encryption')
@UseGuards(E2eeOnGuard)
export class E2eeRecordsController {
  constructor(private readonly e2eeRecordsService: E2eeRecordsService) {}

  @Get()
  @Throttle(READ_LIMIT)
  @ApiOkResponse({ type: DmEncryptionDto })
  @CheckedElsewhere('members of the DM only; checked in the service')
  async getRecords(
    @Req() req: AuthenticatedRequest,
    @Param('id', ParseUUIDPipe) id: string,
  ): Promise<DmEncryptionDto> {
    return this.e2eeRecordsService.getRecords(req.user.id, id);
  }

  @Post()
  @HttpCode(HttpStatus.OK)
  @Throttle(WRITE_LIMIT)
  @ApiOkResponse({ type: DmEncryptionDto })
  @CheckedElsewhere(
    'members of the DM, on their own device; checked in the service',
  )
  async postRecords(
    @Req() req: AuthenticatedRequest,
    @SessionId() sessionId: string | undefined,
    @Param('id', ParseUUIDPipe) id: string,
    @Body() dto: PostDmEncryptionDto,
  ): Promise<DmEncryptionDto> {
    if (!sessionId) {
      throw new BadRequestException('Could not determine current session', {
        description: 'Bad Request',
        errorCode: ErrorCode.CURRENT_SESSION_UNKNOWN,
      });
    }
    return this.e2eeRecordsService.postRecords(
      req.user.id,
      sessionId,
      id,
      dto.records,
    );
  }
}
