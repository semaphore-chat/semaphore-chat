import { describe, expect, it } from 'vitest';
import { claimedKind, pixelSize, shownKind, sniffMedia } from '../../../e2ee/chat/fileTypes';
import { gif, jpeg, png, text, webp } from './fileBytes';

const OCTET = { kind: 'file', blobType: 'application/octet-stream' };
const ftyp = (brand: string) => new Uint8Array([0, 0, 0, 24, ...text(`ftyp${brand}`), 0, 0, 0, 0]);
const webm = new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, ...text('....webm')]);

describe('the type a file is given', () => {
  it.each(['<!doctype html><script>', '<svg xmlns="http://www.w3.org/2000/svg">', '%PDF-1.7'])(
    'never shows %s, whatever it is called',
    (start) => {
      for (const claim of ['image/png', 'video/mp4', 'audio/mpeg', 'text/html', 'image/svg+xml']) {
        expect(shownKind(claim, text(start))).toEqual(OCTET);
      }
    },
  );

  it('shows a listed type whose kind was claimed, under its own name', () => {
    expect(shownKind('IMAGE/JPEG; x=1', png(1, 1))).toEqual({ kind: 'image', blobType: 'image/png' });
    expect(shownKind('audio/webm', webm)).toEqual({ kind: 'audio', blobType: 'audio/webm' });
    expect(shownKind('audio/x-m4a', ftyp('isom'))).toEqual({ kind: 'audio', blobType: 'audio/mp4' });
    expect(shownKind('video/quicktime', ftyp('qt  '))).toEqual({ kind: 'video', blobType: 'video/quicktime' });
    expect(shownKind('video/mp4', png(1, 1))).toEqual(OCTET);
    expect(shownKind('text/plain', png(1, 1))).toEqual(OCTET);
    expect(sniffMedia(ftyp('heic'))).toBeNull();
    expect(sniffMedia(new Uint8Array([0xff, 0xfe, 0x3c, 0]))).toBeNull();
  });

  it('lays out by the claim only for what can be shown', () => {
    expect(['image/png', 'image/svg+xml', 'image/heic', 'video/mp4', 'video/x-matroska', 'audio/ogg'].map(claimedKind)).toEqual(
      ['image', 'file', 'file', 'video', 'file', 'audio'],
    );
  });

  it('reads a picture’s size from its header, or nothing', () => {
    expect(pixelSize(png(60_000, 60_000))).toEqual({ width: 60_000, height: 60_000 });
    expect(pixelSize(jpeg(640, 480))).toEqual({ width: 640, height: 480 });
    expect(pixelSize(webp(8000, 7000))).toEqual({ width: 8000, height: 7000 });
    // The first frame may be larger than the screen
    expect(pixelSize(gif([10, 10], [9000, 8000]))).toEqual({ width: 9000, height: 8000 });
    // So may a later one, or one that starts away from the corner
    const frame = (left: number, top: number, width: number, height: number) =>
      [0x2c, ...[left, top, width, height].flatMap((n) => [n & 255, n >> 8]), 0x80, 1, 2, 3, 4, 5, 6, 2, 1, 0, 0];
    const start = [...gif([10, 10], [1, 1]).subarray(0, 13)];
    const extension = [0x21, 0xf9, 4, 0, 0, 0, 0, 0];
    expect(pixelSize(new Uint8Array([...start, ...frame(0, 0, 10, 10), ...extension, ...frame(5, 7, 9000, 8000), 0x3b]))).toEqual({
      width: 9005,
      height: 8007,
    });
    // Its header alone names no frame
    expect(pixelSize(new Uint8Array([...start, 0x3b]))).toBeNull();
    expect(pixelSize(png(5, 5).subarray(0, 12))).toBeNull();
    expect(pixelSize(new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0xff, 0xff]))).toBeNull();
  });
});

const u32 = (value: number) => [value >>> 24, (value >>> 16) & 255, (value >>> 8) & 255, value & 255];
const box = (type: string, ...parts: (number[] | Uint8Array)[]): number[] => {
  const body = parts.flatMap((part) => [...part]);
  return [...u32(8 + body.length), ...text(type), ...body];
};
const ispe = (width: number, height: number) => box('ispe', [0, 0, 0, 0], u32(width), u32(height));
const meta = (...sizes: number[][]) => box('meta', [0, 0, 0, 0], box('iprp', box('ipco', ...sizes)));
const tkhd = (width: number, height: number) =>
  box('tkhd', new Array<number>(76).fill(0), u32(width * 65536), u32(height * 65536));
const moov = (width: number, height: number) => box('moov', box('trak', tkhd(width, height)));
const avif = (brand: string, ...rest: number[][]) => new Uint8Array([...box('ftyp', text(brand), u32(0)), ...rest.flat()]);

describe('an AVIF picture’s size', () => {
  it('is the largest its size boxes claim', () => {
    expect(pixelSize(avif('avif', meta(ispe(512, 512), ispe(4000, 3000), ispe(320, 240))))).toEqual({ width: 4000, height: 3000 });
    expect(pixelSize(avif('avis', meta(ispe(10, 10)), moov(30_000, 30_000)))).toEqual({ width: 30_000, height: 30_000 });
    // A large data box may follow
    expect(pixelSize(avif('avif', meta(ispe(8, 8)), [...u32(5_000_000), ...text('mdat')]))).toEqual({ width: 8, height: 8 });
  });

  it.each([
    ['sizes none of which covers the others', avif('avif', meta(ispe(1, 60_000), ispe(60_000, 1)))],
    ['an empty size', avif('avif', meta(ispe(0, 4), ispe(2, 2)))],
    ['no `meta` box in what is read', avif('avif', box('free', ispe(1, 1)), [...u32(5_000_000), ...text('mdat')], meta(ispe(30_000, 30_000)))],
    ['two `meta` boxes', avif('avif', meta(ispe(1, 1)), meta(ispe(30_000, 30_000)))],
    ['a `meta` box cut short', avif('avif', meta(ispe(1, 1)).slice(0, -4))],
    ['a sequence without its tracks', avif('avis', meta(ispe(1, 1)))],
  ])('cannot be read with %s', (_name, head) => {
    expect(pixelSize(head)).toBeNull();
  });
});
