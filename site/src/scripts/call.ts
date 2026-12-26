import { $, $$ } from './dom';

export function call() {
  // the welcome call: leaving also ends your share; joining again is a plain join, as in the app
  for (const c of $$('.call')) {
    const share = $<HTMLInputElement>('.sh', c);
    const join = $<HTMLInputElement>('.rj', c);
    if (!share) continue;
    $('.leave', c).addEventListener('click', () => { join.checked = share.checked = false; join.focus(); });
    join.addEventListener('change', () => { share.checked = false; });
  }
  // sounds light up, then rest: one at a time
  let rest: number | undefined;
  for (const pad of $$('.pad')) {
    const input = $<HTMLInputElement>('input', pad);
    input.addEventListener('change', () => {
      if (!input.checked) return;
      for (const other of $$<HTMLInputElement>('.pad input')) if (other !== input) other.checked = false;
      clearTimeout(rest);
      rest = window.setTimeout(() => { input.checked = false; }, 2500);
    });
  }
}
