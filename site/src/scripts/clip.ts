// A posted clip plays when pressed, with the app's player controls.
import { $, $$ } from './dom';
import { load } from './video';

const mmss = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;

export function clips() {
  for (const c of $$('.clip')) {
    const v = $<HTMLVideoElement>('video', c);
    if (!v) continue;
    const big = $('.cbig', c), seek = $<HTMLInputElement>('.cseek', c), play = $('.cplay', c);
    const toggle = () => {
      load(v);
      if (v.paused) { c.classList.add('open'); v.play().catch(() => {}); } else v.pause();
    };
    const state = () => {
      c.classList.toggle('playing', !v.paused);
      play.setAttribute('aria-label', !v.paused ? 'Pause' : v.ended ? 'Replay' : 'Play');
    };
    big.addEventListener('click', () => { toggle(); play.focus(); });
    v.addEventListener('click', toggle);
    play.addEventListener('click', toggle);
    v.addEventListener('loadeddata', () => v.classList.add('on'));
    for (const e of ['play', 'pause', 'ended']) v.addEventListener(e, state);
    v.addEventListener('timeupdate', () => {
      seek.value = String(v.currentTime);
      $('.ctime', c).textContent = `${mmss(v.currentTime)} / ${mmss(v.duration || +seek.max)}`;
    });
    seek.addEventListener('input', () => { load(v); v.currentTime = +seek.value; });
    $<HTMLSelectElement>('.cspeed', c).addEventListener('change', (e) => { v.playbackRate = +(e.target as HTMLSelectElement).value; });
    const mute = $('.cmute', c), volume = $<HTMLInputElement>('.cvol', c);
    mute.addEventListener('click', () => { v.muted = !v.muted; });
    volume.addEventListener('input', () => { v.volume = +volume.value / 100; v.muted = false; });
    v.addEventListener('volumechange', () => {
      const muted = v.muted || !v.volume;
      c.classList.toggle('muted', muted);
      mute.setAttribute('aria-label', muted ? 'Unmute' : 'Mute');
    });
    const full = $('.cfull', c);
    full.addEventListener('click', () => (document.fullscreenElement ? document.exitFullscreen() : c.requestFullscreen?.()));
    document.addEventListener('fullscreenchange', () => full.setAttribute('aria-label', document.fullscreenElement === c ? 'Exit full screen' : 'Full screen'));
    new IntersectionObserver((l) => { if (!l[l.length - 1]!.isIntersecting && !v.paused) v.pause(); }).observe(c);
    document.addEventListener('visibilitychange', () => { if (document.hidden) v.pause(); });
  }
}
