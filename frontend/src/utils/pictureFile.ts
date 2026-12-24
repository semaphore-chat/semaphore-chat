/** What the app takes as an avatar, a banner or a community picture, and why a file is refused. */

/** The types the server takes (`UserAvatarValidationStrategy`, `CommunityBannerValidationStrategy`). */
export const PICTURE_TYPES = ['image/jpeg', 'image/png', 'image/gif', 'image/webp'] as const;

const MB = 1024 * 1024;
/** The most the server takes: avatars and profile banners (`UserAvatarValidationStrategy`). */
export const USER_PICTURE_MAX_BYTES = 10 * MB;
/** Community pictures and banners (`CommunityBannerValidationStrategy`). */
export const COMMUNITY_PICTURE_MAX_BYTES = 25 * MB;
/** The largest still picture that can be picked: the crop step shrinks it before it is uploaded. */
export const PICTURE_INPUT_MAX_BYTES = 25 * MB;

/** A limit, as the error texts say it. */
export const inMegabytes = (bytes: number): string => `${bytes / MB} MB`;

/** Why a file can't be a picture of at most `maxBytes`, or null when it can. */
export function checkPicture(file: { type: string; size: number }, maxBytes: number): string | null {
  if (!(PICTURE_TYPES as readonly string[]).includes(file.type)) return 'Pick a JPEG, PNG, GIF or WebP image.';
  if (file.size > maxBytes) return `Pick an image of ${inMegabytes(maxBytes)} or less.`;
  return null;
}

const ascii = (bytes: Uint8Array, at: number, length: number): string =>
  String.fromCharCode(...bytes.subarray(at, at + length));

const EXTENSIONS: Record<(typeof PICTURE_TYPES)[number], RegExp> = {
  'image/jpeg': /\.(jpe?g|jfif)$/i,
  'image/png': /\.a?png$/i,
  'image/gif': /\.gif$/i,
  'image/webp': /\.webp$/i,
};

/** What the bytes say the picture is, or null for none of the types taken. */
function sniffType(bytes: Uint8Array): (typeof PICTURE_TYPES)[number] | null {
  if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return 'image/jpeg';
  if (bytes[0] === 0x89 && ascii(bytes, 1, 3) === 'PNG') return 'image/png';
  if (ascii(bytes, 0, 4) === 'GIF8') return 'image/gif';
  if (ascii(bytes, 0, 4) === 'RIFF' && ascii(bytes, 8, 4) === 'WEBP') return 'image/webp';
  return null;
}

/**
 * The file typed and named as its bytes say: the browser types a file by its name, which may be wrong, and the server
 * refuses a type the content doesn't match.
 */
export function asWhatItIs(file: File, bytes: Uint8Array): File {
  const type = sniffType(bytes);
  if (type === null || type === file.type) return file;
  const extension = type === 'image/jpeg' ? 'jpg' : type.slice('image/'.length);
  const name = EXTENSIONS[type].test(file.name)
    ? file.name
    : `${file.name.replace(/\.[^.]*$/, '') || 'picture'}.${extension}`;
  return new File([file], name, { type, lastModified: file.lastModified });
}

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
