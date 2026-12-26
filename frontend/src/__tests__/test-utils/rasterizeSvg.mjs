/**
 * An SVG as RGBA pixels at a device pixel ratio, drawn by sharp.
 * Plain JavaScript with its own `.d.mts`: importing sharp from a TypeScript test would bring Node's types into the
 * browser code's type check (`setTimeout` and friends change).
 */
import { Buffer } from 'node:buffer';
import sharp from 'sharp';

export async function rasterizeSvg(svg, ratio) {
  const { data, info } = await sharp(Buffer.from(svg), { density: 72 * ratio })
    .ensureAlpha()
    .raw()
    .toBuffer({ resolveWithObject: true });
  return { width: info.width, height: info.height, data };
}
