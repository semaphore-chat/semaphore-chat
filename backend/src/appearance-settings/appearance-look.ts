import { UserAppearanceSettings } from '@prisma/client';
import { namedThemes, nearestAccent } from '@semaphore-chat/shared';
import type { CustomLookDto } from './dto/custom-look.dto';

/** The colors an app without themes draws: `baseColor`, `accentColor`, `intensity` in a response. */
export interface ServedColors {
  baseColor: string;
  accentColor: string;
  intensity: string;
}

/** The tint of each intensity: `intensity` in `design/colour.json`. */
const INTENSITY_TINTS = [
  ['minimal', 1],
  ['balanced', 2.5],
  ['vibrant', 5],
] as const;

function nearestIntensity(tint: number): string {
  return INTENSITY_TINTS.reduce((best, next) =>
    Math.abs(next[1] - tint) < Math.abs(best[1] - tint) ? next : best,
  )[0];
}

function withAccent(baseColor: string, intensity: string): ServedColors {
  return { baseColor, accentColor: nearestAccent(baseColor), intensity };
}

/** The look of a mode (the `themeMode` column's, unless given), as an app without themes can draw it. */
export function servedColors(
  row: UserAppearanceSettings,
  themeMode: string = row.themeMode,
): ServedColors {
  const light = themeMode === 'light';
  const themeId = light ? row.lightTheme : row.darkTheme;
  if (themeId) {
    const theme = namedThemes.find(({ id }) => id === themeId);
    if (theme) {
      return withAccent(theme.older.baseColor, theme.older.intensity);
    }
  } else {
    const look = (light
      ? row.customLight
      : row.customDark) as unknown as CustomLookDto | null;
    if (look) {
      return withAccent(look.base, nearestIntensity(look.tint));
    }
  }
  return {
    baseColor: row.baseColor,
    accentColor: row.accentColor,
    intensity: row.intensity,
  };
}
