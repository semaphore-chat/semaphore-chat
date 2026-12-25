import {
  Body,
  Controller,
  Get,
  HttpCode,
  Patch,
  Post,
  Req,
  UseGuards,
} from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import type { AuthenticatedRequest } from '@/types';
import {
  CheckOidcProviderDto,
  OidcProviderCheckResponseDto,
  OidcSettingsResponseDto,
  UpdateOidcSettingsDto,
} from './dto/oidc-settings.dto';
import { OwnerGuard } from './owner.guard';
import { OidcSettingsService } from './oidc-settings.service';

const OWNERS = 'instance owners only: OwnerGuard';

@Controller('instance/oidc')
@UseGuards(JwtAuthGuard, OwnerGuard)
export class OidcSettingsController {
  constructor(private readonly settings: OidcSettingsService) {}

  @Get()
  @CheckedElsewhere(OWNERS)
  @ApiOkResponse({ type: OidcSettingsResponseDto })
  get(@Req() req: AuthenticatedRequest): Promise<OidcSettingsResponseDto> {
    return this.settings.view(req.user.id);
  }

  @Patch()
  @CheckedElsewhere(OWNERS)
  @ApiOkResponse({ type: OidcSettingsResponseDto })
  update(
    @Req() req: AuthenticatedRequest,
    @Body() dto: UpdateOidcSettingsDto,
  ): Promise<OidcSettingsResponseDto> {
    return this.settings.update(req.user.id, dto);
  }

  @Post('check')
  @HttpCode(200)
  @CheckedElsewhere(OWNERS)
  @ApiOkResponse({ type: OidcProviderCheckResponseDto })
  check(
    @Body() dto: CheckOidcProviderDto,
  ): Promise<OidcProviderCheckResponseDto> {
    return this.settings.check(dto);
  }
}
