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
    expect(pixelSize(png(5, 5).subarray(0, 12))).toBeNull();
    expect(pixelSize(new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0xff, 0xff]))).toBeNull();
  });
});
