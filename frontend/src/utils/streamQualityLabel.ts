/** The words on a shared screen's tile for what is arriving: "1080p 60", "4K 60", or the size alone. */

/** Heights people know. A picture within 5% of one is named by it (a window a few pixels short of 1080). */
const STANDARD_HEIGHTS = [360, 480, 540, 720, 900, 1080, 1200, 1440, 1600, 2160, 4320];
const SPECIAL_NAMES: Record<number, string> = { 2160: '4K', 4320: '8K' };
const COMMON_FPS = [15, 24, 30, 60, 120, 144];
const HEIGHT_TOLERANCE = 0.05;
/** A measured rate this close to a common one is that rate (59 is 60). */
const FPS_TOLERANCE = 2;

/**
 * The size's name, by the shorter side, so a portrait share of 1080x1920 is "1080p" and an ultrawide
 * 3440x1440 is "1440p". An unusual size keeps its own number ("678p").
 */
export function sizeName(width: number, height: number): string {
  const side = Math.round(Math.min(width, height));
  const standard = STANDARD_HEIGHTS.find((h) => Math.abs(side - h) <= h * HEIGHT_TOLERANCE);
  const named = standard ?? side;
  return SPECIAL_NAMES[named] ?? `${named}p`;
}

/** Null until there is a picture; the size alone until the frame rate is known. */
export function streamQualityLabel(width: number, height: number, fps: number | null): string | null {
  if (!(width > 0 && height > 0)) return null;
  const size = sizeName(width, height);
  if (fps === null || !(fps >= 1)) return size;
  const common = COMMON_FPS.find((rate) => Math.abs(fps - rate) <= FPS_TOLERANCE);
  return `${size} ${common ?? Math.round(fps)}`;
}
