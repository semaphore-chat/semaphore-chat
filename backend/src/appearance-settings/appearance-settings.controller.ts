import {
  Controller,
  Get,
  Patch,
  Body,
  UseGuards,
  UseInterceptors,
  Request,
} from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { AppearanceSettingsService } from './appearance-settings.service';
import { UpdateAppearanceSettingsDto } from './dto/update-appearance-settings.dto';
import { AppearanceSettingsResponseDto } from './dto/appearance-settings-response.dto';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';
import { CustomLookKeysInterceptor } from './custom-look-keys.interceptor';

@Controller('appearance-settings')
@UseGuards(JwtAuthGuard)
export class AppearanceSettingsController {
  constructor(
    private readonly appearanceSettingsService: AppearanceSettingsService,
  ) {}

  /**
   * Get current user's appearance settings
   */
  @Get()
  @ApiOkResponse({ type: AppearanceSettingsResponseDto })
  @CheckedElsewhere('own user id only')
  async getSettings(
    @Request() req: { user: { id: string } },
  ): Promise<AppearanceSettingsResponseDto> {
    return this.appearanceSettingsService.getUserSettings(req.user.id);
  }

  /**
   * Update current user's appearance settings
   */
  @Patch()
  @ApiOkResponse({ type: AppearanceSettingsResponseDto })
  @CheckedElsewhere('own user id only')
  @UseInterceptors(CustomLookKeysInterceptor)
  async updateSettings(
    @Request() req: { user: { id: string } },
    @Body() dto: UpdateAppearanceSettingsDto,
  ): Promise<AppearanceSettingsResponseDto> {
    return this.appearanceSettingsService.updateUserSettings(req.user.id, dto);
  }
}
