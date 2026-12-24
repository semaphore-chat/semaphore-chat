/** What the app takes as an avatar, a banner or a community picture, and why a file is refused. */

/** The types the server takes (`UserAvatarValidationStrategy`, `CommunityBannerValidationStrategy`). */
export const PICTURE_TYPES = ['image/jpeg', 'image/png', 'image/gif', 'image/webp'] as const;
export const PICTURE_MAX_BYTES = 10 * 1024 * 1024;

/** Why a picked file can't be a picture, or null when it can. */
export function checkPicture(file: { type: string; size: number }): string | null {
  if (!(PICTURE_TYPES as readonly string[]).includes(file.type)) return 'Pick a JPEG, PNG, GIF or WebP image.';
  if (file.size > PICTURE_MAX_BYTES) return 'Pick an image of 10 MB or less.';
  return null;
}
