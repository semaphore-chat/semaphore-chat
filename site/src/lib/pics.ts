import type { ImageMetadata } from 'astro';
import { existsSync } from 'node:fs';

const all = import.meta.glob<{ default: ImageMetadata }>('../pics/**/*.webp', { eager: true });

/** A picture in src/pics by name, e.g. `av-frog` or `video/shooter`. */
export function picture(name: string): ImageMetadata {
  const found = all[`../pics/${name}.webp`];
  if (!found) throw new Error(`missing picture: src/pics/${name}.webp`);
  return found.default;
}

/** The videos of a shared screen that SITE_VIDEO_DIR holds; none without it (the still shows). */
export function videos(name: string): { src: string; type: string }[] {
  const dir = process.env.SITE_VIDEO_DIR;
  if (!dir) return [];
  return ['mp4', 'webm'].filter((e) => existsSync(`${dir}/${name}.${e}`)).map((e) => ({ src: `/video/${name}.${e}`, type: `video/${e}` }));
}
