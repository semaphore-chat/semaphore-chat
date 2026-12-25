import { describe, it, expect } from 'vitest';
import { CROP_MAX_ZOOM, clampView, cropRect, initialView, outputSize, panBy, zoomAt } from '../../kit/fields/cropMath';

const wide = { width: 1200, height: 800 };
const tall = { width: 400, height: 900 };

describe('cropRect', () => {
  it('starts as the largest centred part in the ratio', () => {
    expect(cropRect(wide, 1, initialView(wide))).toEqual({ x: 200, y: 0, width: 800, height: 800 });
    expect(cropRect(tall, 1, initialView(tall))).toEqual({ x: 0, y: 250, width: 400, height: 400 });
    expect(cropRect(wide, 3, initialView(wide))).toEqual({ x: 0, y: 200, width: 1200, height: 400 });
    expect(cropRect({ width: 3000, height: 500 }, 3, { zoom: 1, x: 1500, y: 250 })).toEqual({ x: 750, y: 0, width: 1500, height: 500 });
  });

  it('stays inside the picture and the zoom range, whatever the view says', () => {
    expect(clampView(wide, 1, { zoom: 0.2, x: -50, y: 9000 })).toEqual({ zoom: 1, x: 400, y: 400 });
    expect(clampView(wide, 1, { zoom: 99, x: 9000, y: 9000 })).toEqual({ zoom: CROP_MAX_ZOOM, x: 1100, y: 700 });
  });
});

describe('panBy', () => {
  it('moves the picture with the pointer, by a share of the frame, and stops at the edges', () => {
    expect(panBy(wide, 1, initialView(wide), 0.1, 0).x).toBe(520);
    expect(panBy(wide, 1, initialView(wide), 5, 0).x).toBe(400);
    expect(panBy(wide, 1, initialView(wide), -5, 0).x).toBe(800);
    // Nothing to move down or up at this zoom.
    expect(panBy(wide, 1, initialView(wide), 0, 0.5).y).toBe(400);
  });
});

describe('zoomAt', () => {
  it('keeps the point under the pointer where it is', () => {
    const start = initialView(wide);
    const before = cropRect(wide, 1, start);
    const after = cropRect(wide, 1, zoomAt(wide, 1, start, 2, 0.25, 0.75));
    expect(after.x + 0.25 * after.width).toBeCloseTo(before.x + 0.25 * before.width);
    expect(after.y + 0.75 * after.height).toBeCloseTo(before.y + 0.75 * before.height);
    expect(after.width).toBe(400);
  });

  it('zooms about the centre, and back out again', () => {
    const zoomed = zoomAt(wide, 1, initialView(wide), 2);
    expect(zoomed).toEqual({ zoom: 2, x: 600, y: 400 });
    expect(zoomAt(wide, 1, zoomed, 1)).toEqual(initialView(wide));
  });
});

describe('outputSize', () => {
  it('caps the width, never scales up, and keeps the ratio', () => {
    expect(outputSize(4000, 1, 1024)).toEqual({ width: 1024, height: 1024 });
    expect(outputSize(300.4, 1, 1024)).toEqual({ width: 300, height: 300 });
    expect(outputSize(4000, 3, 1500)).toEqual({ width: 1500, height: 500 });
    expect(outputSize(0.2, 3, 1500)).toEqual({ width: 1, height: 1 });
  });
});
