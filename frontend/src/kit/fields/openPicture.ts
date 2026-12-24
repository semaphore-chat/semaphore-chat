import { isAnimatedPicture } from '../../utils/pictureFile';

/** A picked picture, decoded and ready to crop. */
export interface PictureSource {
  file: File;
  /** An address of the file; whoever holds the source revokes it. */
  url: string;
  image: HTMLImageElement;
  /** As shown: the browser applies the EXIF orientation. */
  width: number;
  height: number;
}

/**
 * Decodes a picked file. Null for one that moves (it is uploaded as picked: a canvas would freeze it). Throws when
 * the browser can't decode it.
 */
export async function openPicture(file: File): Promise<PictureSource | null> {
  const url = URL.createObjectURL(file);
  let keep = false;
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    if (isAnimatedPicture(new Uint8Array(await file.arrayBuffer()))) return null;
    keep = true;
    return { file, url, image, width: image.naturalWidth, height: image.naturalHeight };
  } finally {
    if (!keep) URL.revokeObjectURL(url);
  }
}
