// Shared screens: the footage plays while on screen, over the still that is already there.
import { $$ } from './dom';
import { choices, save } from './store';
import { load } from './video';

export function shares() {
  const videos = $$<HTMLVideoElement>('video.scv').filter((v) => !v.closest('.rep,.clip'));
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const saveData = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData;
  const seen = new Set<Element>();
  const buttons = $$<HTMLButtonElement>('.vstop');
  // one clock for every copy of a share, so they agree
  const sync = (v: HTMLVideoElement) => {
    const f = () => { v.currentTime = (performance.now() / 1000) % v.duration; };
    if (v.readyState) f();
    else v.addEventListener('loadedmetadata', f, { once: true });
  };
  const run = () => {
    const may = !reduced.matches && !saveData;
    for (const v of videos) {
      const go = may && !choices.still;
      v.classList.toggle('on', may && v.readyState > 1);
      if (go && !document.hidden && seen.has(v)) {
        load(v);
        if (v.paused) { sync(v); v.play().catch(() => {}); }
      } else v.pause();
    }
    for (const b of buttons) {
      b.textContent = choices.still ? 'Play video' : 'Pause video';
      b.style.visibility = saveData ? 'hidden' : '';
    }
  };
  // a jump while it loads leaves the first frame late: look again once there is one
  for (const v of videos) for (const e of ['seeked', 'playing', 'loadeddata']) v.addEventListener(e, run);
  const near = new IntersectionObserver((list) => {
    for (const e of list) if (e.isIntersecting && !reduced.matches && !saveData && !choices.still) load(e.target as HTMLVideoElement);
  }, { rootMargin: '300px' });
  const visible = new IntersectionObserver((list) => {
    for (const e of list) if (e.isIntersecting) seen.add(e.target); else seen.delete(e.target);
    run();
  });
  // only after the page itself has loaded, so the footage adds nothing to it
  const start = () => { for (const v of videos) { near.observe(v); visible.observe(v); } };
  if (document.readyState === 'complete') start();
  else addEventListener('load', start, { once: true });
  for (const b of buttons) b.addEventListener('click', () => { choices.still = choices.still ? 0 : 1; save(); run(); });
  document.addEventListener('visibilitychange', run);
  reduced.addEventListener('change', run);
  run();
}
