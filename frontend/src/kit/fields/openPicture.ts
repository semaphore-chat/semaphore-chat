import { asWhatItIs, isAnimatedPicture } from '../../utils/pictureFile';

/** A picked picture, decoded and ready to crop. */
export interface PictureSource {
  /** Typed and named as its bytes say. */
  file: File;
  /** An address of the file; whoever holds the source revokes it. */
  url: string;
  image: HTMLImageElement;
  /** As shown: the browser applies the EXIF orientation. */
  width: number;
  height: number;
}

/**
 * Decodes a picked file. One that moves comes back as a `File`, to upload as picked (a canvas would freeze it), typed
 * and named as its bytes say. Throws when the browser can't decode it.
 */
export async function openPicture(picked: File): Promise<PictureSource | File> {
  const bytes = new Uint8Array(await picked.arrayBuffer());
  const file = asWhatItIs(picked, bytes);
  const url = URL.createObjectURL(file);
  let keep = false;
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    if (isAnimatedPicture(bytes)) return file;
    keep = true;
    return { file, url, image, width: image.naturalWidth, height: image.naturalHeight };
  } finally {
    if (!keep) URL.revokeObjectURL(url);
  }
}
