import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { isAnimatedPicture } from '../../utils/pictureFile';
import { openPicture, type PictureSource } from '../../kit/fields/openPicture';
import { exportType } from '../../kit/fields/exportPicture';

const text = (value: string) => Array.from(value, (c) => c.charCodeAt(0));
const be = (n: number) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
const le = (n: number) => be(n).reverse();

/** A 1×1 GIF with a two-colour table, `frames` frames, each behind a graphic control extension. */
const gif = (frames: number) => [
  ...text('GIF89a'), 1, 0, 1, 0, 0x80, 0, 0, 0, 0, 0, 255, 255, 255,
  // The loop extension, which a still GIF may carry too.
  0x21, 0xff, 11, ...text('NETSCAPE2.0'), 3, 1, 0, 0, 0,
  ...Array.from({ length: frames }, () => [0x21, 0xf9, 4, 0, 10, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0]).flat(),
  0x3b,
];
const webp = (...chunks: [string, number][]) => [
  ...text('RIFF'), ...le(0), ...text('WEBP'),
  ...chunks.flatMap(([name, length]) => [...text(name), ...le(length), ...new Array<number>(length + (length % 2)).fill(0)]),
];
const png = (...chunks: [string, number][]) => [
  0x89, ...text('PNG'), 13, 10, 26, 10,
  ...chunks.flatMap(([name, length]) => [...be(length), ...text(name), ...new Array<number>(length + 4).fill(0)]),
];
const moves = (bytes: number[]) => isAnimatedPicture(new Uint8Array(bytes));

describe('isAnimatedPicture', () => {
  it('counts a GIF frame by frame', () => {
    expect(moves(gif(1))).toBe(false);
    expect(moves(gif(2))).toBe(true);
    expect(moves(gif(2).slice(0, 30))).toBe(false);
  });

  it('finds an animated WebP by its ANIM chunk, odd lengths included', () => {
    expect(moves(webp(['VP8 ', 5]))).toBe(false);
    expect(moves(webp(['VP8X', 10], ['ICCP', 3], ['ANIM', 6]))).toBe(true);
  });

  it('finds an animated PNG by its acTL chunk', () => {
    expect(moves(png(['IHDR', 13], ['IDAT', 8]))).toBe(false);
    expect(moves(png(['IHDR', 13], ['acTL', 8], ['IDAT', 8]))).toBe(true);
  });

  it('takes a JPEG, and junk, as still', () => {
    expect(moves([0xff, 0xd8, 0xff, 0xe0])).toBe(false);
    expect(moves([])).toBe(false);
  });
});

describe('openPicture', () => {
  beforeEach(() => {
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: vi.fn(() => 'blob:picked'), revokeObjectURL: vi.fn() }));
    // jsdom decodes no picture.
    HTMLImageElement.prototype.decode = () => Promise.resolve();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    delete (HTMLImageElement.prototype as Partial<HTMLImageElement>).decode;
  });

  const named = (bytes: number[], name: string, type: string) => new File([new Uint8Array(bytes)], name, { type });

  it('takes the type from the bytes, so a PNG named .jpg is saved as a PNG', async () => {
    const source = (await openPicture(named(png(['IHDR', 13]), 'logo.jpg', 'image/jpeg'))) as PictureSource;
    expect(source.file.name).toBe('logo.png');
    expect(source.file.type).toBe('image/png');
    expect(exportType(source.file.type)).toBe('image/png');
  });

  it('re-types and renames a moving picture handed back as picked', async () => {
    const file = (await openPicture(named(gif(2), 'party.png', 'image/png'))) as File;
    expect(file).toBeInstanceOf(File);
    expect(file.name).toBe('party.gif');
    expect(file.type).toBe('image/gif');
  });

  it('leaves a rightly named file as it is', async () => {
    const picked = named(gif(2), 'party.GIF', 'image/gif');
    expect(await openPicture(picked)).toBe(picked);
  });
});
