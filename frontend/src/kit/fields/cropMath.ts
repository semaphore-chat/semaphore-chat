/**
 * The crop step's geometry, in the picture's own pixels (as it is shown, its EXIF orientation applied), so it does
 * not depend on how large the frame is drawn. `ratio` is the crop's width over its height.
 */

export interface Size {
  width: number;
  height: number;
}

/** How the picture sits in the frame: how far it is zoomed (1 just covers the frame) and the point at its centre. */
export interface CropView {
  zoom: number;
  x: number;
  y: number;
}

export interface CropRect extends Size {
  x: number;
  y: number;
}

export const CROP_MAX_ZOOM = 4;

/** How a picture is shown: a person's (`round`), a community's (`rounded`), or a banner. */
export type PictureShape = 'round' | 'rounded' | 'banner';

/** Each shape's ratio and the widest picture saved for it. */
export const CROP_SHAPES: Record<PictureShape, { ratio: number; maxWidth: number }> = {
  round: { ratio: 1, maxWidth: 1024 },
  rounded: { ratio: 1, maxWidth: 1024 },
  banner: { ratio: 3, maxWidth: 1500 },
};

const clamp = (value: number, min: number, max: number): number => Math.min(max, Math.max(min, value));

/** The part of the picture the frame shows at `zoom`. */
function cropSize(image: Size, ratio: number, zoom: number): Size {
  const wider = image.width / image.height > ratio;
  const width = wider ? image.height * ratio : image.width;
  const height = wider ? image.height : image.width / ratio;
  return { width: width / zoom, height: height / zoom };
}

/** The view with its zoom in range and the frame inside the picture. */
export function clampView(image: Size, ratio: number, view: CropView): CropView {
  const zoom = clamp(view.zoom, 1, CROP_MAX_ZOOM);
  const { width, height } = cropSize(image, ratio, zoom);
  return {
    zoom,
    x: clamp(view.x, width / 2, image.width - width / 2),
    y: clamp(view.y, height / 2, image.height - height / 2),
  };
}

/** The start, and Reset: not zoomed, centred. */
export const initialView = (image: Size): CropView => ({ zoom: 1, x: image.width / 2, y: image.height / 2 });

export function cropRect(image: Size, ratio: number, view: CropView): CropRect {
  const { zoom, x, y } = clampView(image, ratio, view);
  const { width, height } = cropSize(image, ratio, zoom);
  return { x: x - width / 2, y: y - height / 2, width, height };
}

/**
 * Moves the picture under the frame by a share of the frame (`dx` 0.1: a tenth of its width to the right), as a drag
 * does: the picture follows the pointer.
 */
export function panBy(image: Size, ratio: number, view: CropView, dx: number, dy: number): CropView {
  const rect = cropRect(image, ratio, view);
  return clampView(image, ratio, { zoom: view.zoom, x: view.x - dx * rect.width, y: view.y - dy * rect.height });
}

/** Zooms so the point of the picture at (`fx`, `fy`) of the frame (0 to 1) stays there. */
export function zoomAt(image: Size, ratio: number, view: CropView, zoom: number, fx = 0.5, fy = 0.5): CropView {
  const before = cropRect(image, ratio, view);
  const next = clamp(zoom, 1, CROP_MAX_ZOOM);
  const after = cropSize(image, ratio, next);
  return clampView(image, ratio, {
    zoom: next,
    x: before.x + fx * before.width + (0.5 - fx) * after.width,
    y: before.y + fy * before.height + (0.5 - fy) * after.height,
  });
}

/** The exported picture's size: the crop's own pixels, no more than `maxWidth` wide, never scaled up. */
export function outputSize(cropWidth: number, ratio: number, maxWidth: number): Size {
  const width = Math.max(1, Math.round(Math.min(cropWidth, maxWidth)));
  return { width, height: Math.max(1, Math.round(width / ratio)) };
}
