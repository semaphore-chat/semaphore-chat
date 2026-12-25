import { Controller, Get, Req } from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { AuthenticatedRequest } from '@/types';
import { AuthMethodsResponseDto } from './dto/oidc-link.dto';
import { OidcLinkService } from './oidc-link.service';

@Controller('auth/methods')
export class AuthMethodsController {
  constructor(private readonly links: OidcLinkService) {}

  /** How the signed-in account can prove who it is. */
  @Get()
  @CheckedElsewhere('own account only')
  @ApiOkResponse({ type: AuthMethodsResponseDto })
  methods(@Req() req: AuthenticatedRequest): Promise<AuthMethodsResponseDto> {
    return this.links.methods(req.user.id);
  }
}
