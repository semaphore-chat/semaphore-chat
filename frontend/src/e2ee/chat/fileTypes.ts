/**
 * What a decrypted file is, by its first bytes. What its sender calls it only says how to lay it out: a type is
 * given to the browser only if it is one listed here and the bytes are of it. Everything else is a file to save.
 */

export type FileKind = 'image' | 'video' | 'audio' | 'file';

export const OCTET_STREAM = 'application/octet-stream';

/** The raster picture types the app shows. */
export const SHOWN_IMAGE_TYPES: readonly string[] = [
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
  'image/avif',
  'image/bmp',
];
const SHOWN_VIDEO_TYPES: readonly string[] = ['video/mp4', 'video/webm', 'video/quicktime'];

/** The most pixels a picture may have to be drawn (as the server's cap for readable ones). */
export const MAX_SHOWN_PIXELS = 50_000_000;

/** A claimed type without parameters, in lower case. */
export const plainType = (claimed: string): string => claimed.split(';')[0].trim().toLowerCase();

/** How a tile is laid out before the file is here. */
export function claimedKind(claimed: string): FileKind {
  const type = plainType(claimed);
  if (SHOWN_IMAGE_TYPES.includes(type)) return 'image';
  if (SHOWN_VIDEO_TYPES.includes(type)) return 'video';
  return type.startsWith('audio/') ? 'audio' : 'file';
}

const ascii = (head: Uint8Array, at: number, length: number): string =>
  String.fromCharCode(...head.subarray(at, at + length));

const starts = (head: Uint8Array, bytes: readonly number[]) => bytes.every((byte, i) => head[i] === byte);

const found = (mime: string) => ({ mime, kind: mime.slice(0, mime.indexOf('/')) as FileKind });

/** The type the first bytes are of, or null for none that is shown. */
export function sniffMedia(head: Uint8Array): { mime: string; kind: FileKind } | null {
  if (starts(head, [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])) return found('image/png');
  if (starts(head, [0xff, 0xd8, 0xff])) return found('image/jpeg');
  if (ascii(head, 0, 6) === 'GIF87a' || ascii(head, 0, 6) === 'GIF89a') return found('image/gif');
  if (ascii(head, 0, 4) === 'RIFF') {
    if (ascii(head, 8, 4) === 'WEBP') return found('image/webp');
    if (ascii(head, 8, 4) === 'WAVE') return found('audio/wav');
    return null;
  }
  if (ascii(head, 0, 2) === 'BM' && head.length >= 26) return found('image/bmp');
  if (ascii(head, 4, 4) === 'ftyp') {
    const brand = ascii(head, 8, 4);
    if (brand === 'avif' || brand === 'avis') return found('image/avif');
    if (brand === 'qt  ') return found('video/quicktime');
    if (brand === 'M4A ' || brand === 'M4B ') return found('audio/mp4');
    if (/^(isom|iso[2-9]|mp4[12]|avc1|M4V |dash|MSNV)$/.test(brand)) return found('video/mp4');
    return null;
  }
  if (starts(head, [0x1a, 0x45, 0xdf, 0xa3])) {
    return ascii(head, 0, 64).includes('webm') ? found('video/webm') : null;
  }
  if (ascii(head, 0, 4) === 'OggS') return found('audio/ogg');
  if (ascii(head, 0, 4) === 'fLaC') return found('audio/flac');
  // MP3: its tag, or a layer III frame
  if (ascii(head, 0, 3) === 'ID3' || (head[0] === 0xff && (head[1] & 0xe6) === 0xe2)) return found('audio/mpeg');
  return null;
}

/** How a file is shown, and the type its Blob gets. */
export function shownKind(claimedMime: string, head: Uint8Array): { kind: FileKind; blobType: string } {
  const claim = plainType(claimedMime);
  const sniffed = sniffMedia(head);
  if (sniffed) {
    if (claim.startsWith(`${sniffed.kind}/`)) return { kind: sniffed.kind, blobType: sniffed.mime };
    // MP4 and WebM hold sound alone too
    if (claim.startsWith('audio/') && (sniffed.mime === 'video/mp4' || sniffed.mime === 'video/webm')) {
      return { kind: 'audio', blobType: sniffed.mime.replace('video/', 'audio/') };
    }
  }
  return { kind: 'file', blobType: OCTET_STREAM };
}

type Size = { width: number; height: number };

const largest = (a: Size | null, b: Size): Size => (a && a.width * a.height >= b.width * b.height ? a : b);

function jpegSize(head: Uint8Array, view: DataView): Size | null {
  let at = 2;
  while (at + 9 <= head.length) {
    if (head[at] !== 0xff) return null;
    const marker = head[at + 1];
    if (marker === 0xff) {
      at += 1;
      continue;
    }
    // A start of frame; C4, C8 and CC are tables and extensions
    if (marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) {
      return { height: view.getUint16(at + 5), width: view.getUint16(at + 7) };
    }
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) at += 2;
    else at += 2 + view.getUint16(at + 2);
  }
  return null;
}

/** The screen, grown to fit every frame in the bytes given. Null where there is no frame. */
function gifSize(head: Uint8Array, view: DataView): Size | null {
  if (head.length < 13) return null;
  const table = (flags: number) => (flags & 0x80 ? 3 * 2 ** ((flags & 0x07) + 1) : 0);
  const size = { width: view.getUint16(6, true), height: view.getUint16(8, true) };
  let frames = 0;
  const skipBlocks = (from: number) => {
    let next = from;
    while (next < head.length && head[next] !== 0) next += head[next] + 1;
    return next + 1;
  };
  let at = 13 + table(head[10]);
  while (at + 10 <= head.length) {
    if (head[at] === 0x21) {
      at = skipBlocks(at + 2);
      continue;
    }
    if (head[at] !== 0x2c) break;
    frames += 1;
    size.width = Math.max(size.width, view.getUint16(at + 1, true) + view.getUint16(at + 5, true));
    size.height = Math.max(size.height, view.getUint16(at + 3, true) + view.getUint16(at + 7, true));
    // Its colors, the code size, then its data
    at = skipBlocks(at + 10 + table(head[at + 9]) + 1);
  }
  return frames > 0 ? size : null;
}

function webpSize(head: Uint8Array, view: DataView): Size | null {
  if (head.length < 30) return null;
  const u24 = (at: number) => head[at] | (head[at + 1] << 8) | (head[at + 2] << 16);
  const chunk = ascii(head, 12, 4);
  if (chunk === 'VP8X') return { width: u24(24) + 1, height: u24(27) + 1 };
  if (chunk === 'VP8 ') return { width: view.getUint16(26, true) & 0x3fff, height: view.getUint16(28, true) & 0x3fff };
  if (chunk === 'VP8L') {
    const bits = view.getUint32(21, true);
    return { width: (bits & 0x3fff) + 1, height: ((bits >>> 14) & 0x3fff) + 1 };
  }
  return null;
}

interface Box {
  readonly type: string;
  readonly from: number;
  readonly to: number;
}

/**
 * The boxes in `from`..`to`, or null if one does not fit. With `more` the file goes on past `to`, so a box that does
 * ends the list.
 */
function boxes(head: Uint8Array, view: DataView, from: number, to: number, more = false): Box[] | null {
  const list: Box[] = [];
  for (let at = from; at + 8 <= to; ) {
    let size = view.getUint32(at);
    let header = 8;
    if (size === 1 && at + 16 <= to) {
      size = view.getUint32(at + 8) * 2 ** 32 + view.getUint32(at + 12);
      header = 16;
    } else if (size === 0) {
      // To the end of the file
      if (more) break;
      size = to - at;
    }
    if (size < header || at + size > to) return more && (size >= header || size === 1) ? list : null;
    list.push({ type: ascii(head, at + 4, 4), from: at + header, to: at + size });
    at += size;
  }
  return list;
}

/** The one box of a type, or null where there is none or more than one. */
const only = (list: Box[] | null, type: string): Box | null => {
  const named = list?.filter((box) => box.type === type) ?? [];
  return named.length === 1 ? named[0] : null;
};

/**
 * The largest size the file's size boxes claim: its pictures' (`ispe`) and, in a sequence, its tracks' (`tkhd`).
 * Null where they can't all be read from the head, or where no one of them covers all the others.
 */
function avifSize(head: Uint8Array, view: DataView): Size | null {
  const top = boxes(head, view, 0, head.length, true);
  // A `meta` box and an `ipco` box begin with their own fields or boxes: four bytes for `meta`
  const meta = only(top, 'meta');
  const iprp = meta && only(boxes(head, view, meta.from + 4, meta.to), 'iprp');
  const ipco = iprp && only(boxes(head, view, iprp.from, iprp.to), 'ipco');
  const properties = ipco && boxes(head, view, ipco.from, ipco.to);
  if (!properties) return null;
  const sizes: Size[] = [];
  for (const box of properties) {
    if (box.type !== 'ispe') continue;
    if (box.to - box.from < 12) return null;
    sizes.push({ width: view.getUint32(box.from + 4), height: view.getUint32(box.from + 8) });
  }
  if (sizes.length === 0 || sizes.some((size) => size.width === 0 || size.height === 0)) return null;

  const sequence = ascii(head, 8, 4) === 'avis';
  const moov = only(top, 'moov');
  if (!moov && (sequence || top?.some((box) => box.type === 'moov'))) return null;
  for (const trak of moov ? (boxes(head, view, moov.from, moov.to) ?? []) : []) {
    if (trak.type !== 'trak') continue;
    const tkhd = only(boxes(head, view, trak.from, trak.to), 'tkhd');
    if (!tkhd || tkhd.to - tkhd.from < 84) return null;
    // 16.16 fixed point, at the end of the box
    sizes.push({ width: view.getUint32(tkhd.to - 8) >>> 16, height: view.getUint32(tkhd.to - 4) >>> 16 });
  }
  const most = sizes.reduce<Size | null>(largest, null)!;
  return sizes.every((size) => size.width <= most.width && size.height <= most.height) ? most : null;
}

/** A picture's width and height from its header, or null where they can't be read. */
export function pixelSize(head: Uint8Array): Size | null {
  const sniffed = sniffMedia(head);
  if (sniffed?.kind !== 'image') return null;
  const view = new DataView(head.buffer, head.byteOffset, head.byteLength);
  let size: Size | null = null;
  if (sniffed.mime === 'image/png') {
    if (head.length >= 24 && ascii(head, 12, 4) === 'IHDR') {
      size = { width: view.getUint32(16), height: view.getUint32(20) };
    }
  } else if (sniffed.mime === 'image/jpeg') size = jpegSize(head, view);
  else if (sniffed.mime === 'image/gif') size = gifSize(head, view);
  else if (sniffed.mime === 'image/webp') size = webpSize(head, view);
  else if (sniffed.mime === 'image/avif') size = avifSize(head, view);
  else if (view.getUint32(14, true) === 12) {
    size = { width: view.getUint16(18, true), height: view.getUint16(20, true) };
  } else {
    size = { width: Math.abs(view.getInt32(18, true)), height: Math.abs(view.getInt32(22, true)) };
  }
  return size && size.width > 0 && size.height > 0 ? size : null;
}
