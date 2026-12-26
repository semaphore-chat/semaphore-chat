import { Injectable } from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import {
  REPLAY_VOICE_SETTING_CHANGED,
  ReplayVoiceSettingChangedEvent,
} from '@/common/events/replay-voice.events';
import { DatabaseService } from '@/database/database.service';
import { Prisma, UserAppearanceSettings } from '@prisma/client';
import { ACCENT_PRIMARY, nearestAccent } from '@semaphore-chat/shared';
import type { AccentName } from '@semaphore-chat/shared';
import { UpdateAppearanceSettingsDto } from './dto/update-appearance-settings.dto';
import { AppearanceSettingsResponseDto } from './dto/appearance-settings-response.dto';
import { CustomLookDto } from './dto/custom-look.dto';
import { servedColors, ServedColors } from './appearance-look';

/** The base colour every new appearance row starts from (the Lounge violet). */
const DEFAULT_BASE_COLOR = '#8e75ff';

@Injectable()
export class AppearanceSettingsService {
  constructor(
    private readonly databaseService: DatabaseService,
    private readonly eventEmitter: EventEmitter2,
  ) {}

  /**
   * Get user appearance settings (creates default if missing)
   */
  async getUserSettings(
    userId: string,
  ): Promise<AppearanceSettingsResponseDto> {
    const row = await this.databaseService.userAppearanceSettings.upsert({
      where: { userId },
      create: {
        userId,
        baseColor: DEFAULT_BASE_COLOR,
        accentColor: nearestAccent(DEFAULT_BASE_COLOR),
        matchSystem: false,
        loadRemoteContent: true,
      },
      update: {},
    });
    return toResponse(row);
  }

  /**
   * Update user appearance settings. See `patchData` for the rules.
   *
   * The rules read the row before they write it, so both happen in one
   * transaction under a per-user lock: two devices saving at once can't mix.
   * An advisory lock, because the row may not exist yet.
   */
  async updateUserSettings(
    userId: string,
    dto: UpdateAppearanceSettingsDto,
  ): Promise<AppearanceSettingsResponseDto> {
    const row = await this.databaseService.$transaction(async (tx) => {
      await tx.$executeRaw`SELECT pg_advisory_xact_lock(hashtext(${`appearance:${userId}`}))`;
      const stored = await tx.userAppearanceSettings.findUnique({
        where: { userId },
      });
      const data = patchData(stored, dto);
      return tx.userAppearanceSettings.upsert({
        where: { userId },
        create: { userId, ...data },
        update: data,
      });
    });
    // After the commit: the calls they are in read the setting again
    if (dto.keepVoiceOutOfReplays !== undefined) {
      this.eventEmitter.emit(REPLAY_VOICE_SETTING_CHANGED, {
        userId,
      } satisfies ReplayVoiceSettingChangedEvent);
    }
    return toResponse(row);
  }
}

function toResponse(
  row: UserAppearanceSettings,
): AppearanceSettingsResponseDto {
  return {
    ...row,
    ...servedColors(row),
    customBaseColor: row.baseColor,
    customIntensity: row.intensity,
    customDark: row.customDark as unknown as CustomLookDto | null,
    customLight: row.customLight as unknown as CustomLookDto | null,
  };
}

/**
 * The two color columns are kept consistent: a `baseColor` wins and derives
 * `accentColor` (an `accentColor` beside it is ignored), while a *changed*
 * `accentColor` derives `baseColor` from the accent's primary.
 */
function colorColumns(
  storedAccent: string | undefined,
  baseColor: string | undefined,
  accentColor: string | undefined,
): { baseColor?: string; accentColor?: string } {
  if (baseColor !== undefined) {
    return { baseColor, accentColor: nearestAccent(baseColor) };
  }
  if (accentColor === undefined) return {};
  if (accentColor === storedAccent) return { accentColor };
  return { accentColor, baseColor: ACCENT_PRIMARY[accentColor as AccentName] };
}

/** `null` clears a JSON column (SQL NULL); `undefined` leaves it alone. */
function jsonColumn(look: CustomLookDto | null | undefined) {
  if (look === undefined) return undefined;
  return look === null ? Prisma.DbNull : { ...look };
}

/**
 * The columns a PATCH writes, given the row as it is.
 *
 * 1. A body with any theme or `custom*` field is from an app that knows
 *    themes: write what it sent. `baseColor` and `intensity` beside them are
 *    the person's own color.
 * 2. Otherwise, while a theme or custom look is set, drop the echoes. Older
 *    apps send back what they were served (with a mode change, say), and an
 *    echo must not end a theme. A color equal to the one served for either mode
 *    is an echo: such an app may still hold the other mode's. An accent alone is
 *    always a pick (apps since 0.11 send a swatch that way), and a lone
 *    intensity is compared with the current mode only.
 * 3. A color that is left was picked in an older app: it replaces both themes
 *    and both custom looks.
 * 4. With none set, the colors are stored as they came.
 *
 * An accent equal to the stored one changes nothing either way: older clients
 * PATCH all three fields, and that echo must not reset a custom base color.
 */
function patchData(
  row: UserAppearanceSettings | null,
  dto: UpdateAppearanceSettingsDto,
) {
  const {
    baseColor,
    accentColor,
    intensity,
    customBaseColor,
    customIntensity,
    darkTheme,
    lightTheme,
    customDark,
    customLight,
    ...rest
  } = dto;
  const served = row ? servedColors(row) : undefined;

  const knowsThemes = [
    darkTheme,
    lightTheme,
    customDark,
    customLight,
    customBaseColor,
    customIntensity,
  ].some((value) => value !== undefined);
  if (knowsThemes) {
    const base = customBaseColor ?? baseColor;
    const ownIntensity = customIntensity ?? intensity;
    return {
      ...rest,
      ...colorColumns(
        row?.accentColor,
        base,
        accentColor === served?.accentColor ? undefined : accentColor,
      ),
      ...(ownIntensity !== undefined && { intensity: ownIntensity }),
      ...(darkTheme !== undefined && { darkTheme }),
      ...(lightTheme !== undefined && { lightTheme }),
      ...(customDark !== undefined && { customDark: jsonColumn(customDark) }),
      ...(customLight !== undefined && {
        customLight: jsonColumn(customLight),
      }),
    };
  }

  const themed =
    !!row &&
    [row.darkTheme, row.lightTheme, row.customDark, row.customLight].some(
      (value) => value !== null,
    );
  if (!themed || !served) {
    return {
      ...rest,
      ...colorColumns(row?.accentColor, baseColor, accentColor),
      ...(intensity !== undefined && { intensity }),
    };
  }

  const looks = [servedColors(row, 'dark'), servedColors(row, 'light')];
  const echoed = (key: keyof ServedColors, value: string | undefined) =>
    looks.some((look) => look[key] === value);
  const pickedBase = echoed('baseColor', baseColor) ? undefined : baseColor;
  const accentAlone = baseColor === undefined && intensity === undefined;
  const pickedAccent =
    !accentAlone && echoed('accentColor', accentColor)
      ? undefined
      : accentColor;
  const intensityAlone = baseColor === undefined && accentColor === undefined;
  const intensityEchoed = intensityAlone
    ? intensity === served.intensity
    : echoed('intensity', intensity);
  const pickedIntensity = intensityEchoed ? undefined : intensity;
  if (!pickedBase && !pickedAccent && !pickedIntensity) return rest;

  const base =
    pickedBase ??
    (pickedAccent
      ? ACCENT_PRIMARY[pickedAccent as AccentName]
      : served.baseColor);
  return {
    ...rest,
    baseColor: base,
    accentColor: nearestAccent(base),
    intensity: pickedIntensity ?? served.intensity,
    darkTheme: null,
    lightTheme: null,
    customDark: Prisma.DbNull,
    customLight: Prisma.DbNull,
  };
}
