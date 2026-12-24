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

const ascii = (bytes: Uint8Array, at: number, length: number): string =>
  String.fromCharCode(...bytes.subarray(at, at + length));

/** A GIF's frames, counted block by block, until the second. */
function gifFrames(bytes: Uint8Array): number {
  const tableSize = (flags: number) => (flags & 0x80 ? 3 * 2 ** ((flags & 0x07) + 1) : 0);
  let at = 13 + tableSize(bytes[10] ?? 0);
  const skipSubBlocks = () => {
    while (at < bytes.length && bytes[at] !== 0) at += bytes[at] + 1;
    at += 1;
  };
  let frames = 0;
  while (at < bytes.length && frames < 2) {
    if (bytes[at] === 0x2c) {
      frames += 1;
      // The descriptor, its colour table, the minimum code size, the data.
      at += 10 + tableSize(bytes[at + 9] ?? 0) + 1;
      skipSubBlocks();
    } else if (bytes[at] === 0x21) {
      at += 2;
      skipSubBlocks();
    } else {
      break;
    }
  }
  return frames;
}

/** Whether a chunked file (PNG from 8, WebP from 12) has a chunk of one of these names. */
function hasChunk(bytes: Uint8Array, start: number, littleEndian: boolean, names: string[]): boolean {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let at = start;
  while (at + 8 <= bytes.length) {
    const name = ascii(bytes, at + (littleEndian ? 0 : 4), 4);
    if (names.includes(name)) return true;
    const length = view.getUint32(at + (littleEndian ? 4 : 0), littleEndian);
    // PNG chunks end in a checksum; RIFF chunks are padded to an even length.
    at += 8 + length + (littleEndian ? length % 2 : 4);
  }
  return false;
}

/** Whether a picture moves (GIF, animated WebP or PNG): drawing it on a canvas would keep one frame only. */
export function isAnimatedPicture(bytes: Uint8Array): boolean {
  if (ascii(bytes, 0, 3) === 'GIF') return gifFrames(bytes) > 1;
  if (ascii(bytes, 0, 4) === 'RIFF' && ascii(bytes, 8, 4) === 'WEBP') return hasChunk(bytes, 12, true, ['ANIM']);
  if (ascii(bytes, 1, 3) === 'PNG') return hasChunk(bytes, 8, false, ['acTL']);
  return false;
}
