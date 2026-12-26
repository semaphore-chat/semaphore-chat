import { $$ } from './dom';

/** Sets a video's poster and sources once it is needed, so it adds nothing to the page's load. */
export function load(v: HTMLVideoElement) {
  if (v.dataset.on) return;
  v.dataset.on = '1';
  if (v.dataset.poster) v.poster = v.dataset.poster;
  const sources = $$<HTMLSourceElement>('source', v);
  if (!sources.length) return;
  for (const s of sources) s.src = s.dataset.src!;
  sources[sources.length - 1]!.addEventListener('error', () => v.remove());
  v.load();
}
