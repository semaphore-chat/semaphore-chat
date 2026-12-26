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
  // the welcome room never starts by itself: only a press does, whatever the motion or data settings say
  const room = $$('.call.wait')[0];
  const live = () => !!room?.classList.contains('live');
  const run = () => {
    const may = !reduced.matches && !saveData;
    for (const v of videos) {
      const waits = !!room?.contains(v);
      const go = waits ? live() : may && !choices.still;
      v.classList.toggle('on', (waits ? live() : may) && v.readyState > 1);
      if (go && !document.hidden && seen.has(v)) {
        load(v);
        if (v.paused) { sync(v); v.play().catch(() => {}); }
      } else v.pause();
    }
    for (const b of buttons) {
      b.textContent = !room && choices.still ? 'Play video' : 'Pause video';
      b.style.visibility = saveData && !room ? 'hidden' : '';
    }
  };
  // a jump while it loads leaves the first frame late: look again once there is one
  for (const v of videos) for (const e of ['seeked', 'playing', 'loadeddata']) v.addEventListener(e, run);
  const near = new IntersectionObserver((list) => {
    for (const e of list) if (e.isIntersecting && !reduced.matches && !saveData && !choices.still && !room?.contains(e.target)) load(e.target as HTMLVideoElement);
  }, { rootMargin: '300px' });
  const visible = new IntersectionObserver((list) => {
    for (const e of list) if (e.isIntersecting) seen.add(e.target); else seen.delete(e.target);
    run();
  });
  // only after the page itself has loaded, so the footage adds nothing to it
  const start = () => { for (const v of videos) { near.observe(v); visible.observe(v); } };
  if (document.readyState === 'complete') start();
  else addEventListener('load', start, { once: true });
  if (room) {
    const play = $$<HTMLButtonElement>('.roomplay', room)[0];
    const set = (on: boolean) => {
      room.classList.toggle('live', on);
      if (on) for (const v of videos) seen.add(v);
      run();
    };
    play?.addEventListener('click', () => { set(true); buttons[0]?.focus({ preventScroll: true }); });
    for (const a of $$('a.cap', room)) a.addEventListener('click', () => set(true));
    for (const b of buttons) b.addEventListener('click', () => { set(false); play?.focus({ preventScroll: true }); });
  } else {
    for (const b of buttons) b.addEventListener('click', () => { choices.still = choices.still ? 0 : 1; save(); run(); });
  }
  document.addEventListener('visibilitychange', run);
  reduced.addEventListener('change', run);
  run();
}
