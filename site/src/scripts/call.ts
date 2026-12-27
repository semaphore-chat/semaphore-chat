import { $, $$ } from './dom';

export function call() {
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
