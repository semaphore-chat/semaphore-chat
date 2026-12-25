import type { CropRect, Size } from './cropMath';
import type { PictureSource } from './openPicture';

const EXTENSION: Record<string, string> = { 'image/jpeg': 'jpg', 'image/png': 'png', 'image/webp': 'webp' };

/** The type a crop is saved as: a type that can be see-through stays so (a still GIF becomes a PNG). */
export function exportType(type: string): 'image/jpeg' | 'image/png' | 'image/webp' {
  if (type === 'image/jpeg' || type === 'image/webp') return type;
  return 'image/png';
}

/** The cropped part of a picture, drawn at `size` on a canvas, as a new file. */
export async function exportPicture(source: PictureSource, rect: CropRect, size: Size): Promise<File> {
  const canvas = document.createElement('canvas');
  canvas.width = size.width;
  canvas.height = size.height;
  const context = canvas.getContext('2d');
  if (!context) throw new Error('No 2d canvas');
  context.imageSmoothingQuality = 'high';
  context.drawImage(source.image, rect.x, rect.y, rect.width, rect.height, 0, 0, size.width, size.height);
  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, exportType(source.file.type), 0.92));
  if (!blob) throw new Error('The canvas could not be saved');
  const base = source.file.name.replace(/\.[^.]*$/, '') || 'picture';
  // The blob's own type: a browser that can't write WebP hands back a PNG.
  return new File([blob], `${base}.${EXTENSION[blob.type] ?? 'png'}`, { type: blob.type });
}
