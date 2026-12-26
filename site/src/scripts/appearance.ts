// Appearance: the Mode buttons, a person's own colors (derived by the app's own code, as
// settings/appearance.rs does), "Start from this theme", and a tile of the other mode switching to it.
import { deriveCustomPalette, derivePalette, type ShadeName } from '../../../frontend/src/theme/derive/derivePalette';
import { namedThemes } from './../lib/shared';
import { $, $$, site } from './dom';
import { background, choices, lightSwitch, save, type Look } from './store';

type Mode = 'dark' | 'light';
const BLUE = '#3b82f6';
const prefix = (m: Mode) => (m === 'light' ? 'tl' : 'td');
const look = (m: Mode): Look => choices.own[m] ?? { base: BLUE, accent: BLUE, tint: 250, shade: 'normal' };
const custom = (m: Mode, l: Look) => deriveCustomPalette(l.base, l.accent, m, l.tint / 100, l.shade as ShadeName);

export function appearance() {
  const lt = lightSwitch();
  const system = matchMedia('(prefers-color-scheme: light)');
  const modes = $$<HTMLInputElement>('[name=mode]');
  const syncMode = () => modes.forEach((r) => { r.checked = r.value === (choices.light === 'system' ? 'system' : lt.checked ? 'light' : 'dark'); });
  const match = () => $('.pickc')?.classList.toggle('match', choices.light === 'system');
  for (const r of modes) {
    r.addEventListener('change', () => {
      lt.checked = r.value === 'light' || (r.value === 'system' && system.matches);
      choices.light = r.value === 'system' ? 'system' : lt.checked ? 1 : 0;
      background();
      save();
      match();
    });
  }
  if (choices.light === 'system') lt.checked = system.matches;
  syncMode();
  match();
  lt.addEventListener('change', match);
  lt.addEventListener('change', syncMode);
  system.addEventListener('change', () => {
    if (choices.light !== 'system') return;
    lt.checked = system.matches;
    syncMode();
    match();
    paint();
  });

  const roles = Object.keys(derivePalette(BLUE, 'dark', 'balanced'));
  const setVars = (el: HTMLElement, palette: Record<string, string> | null, pre = '--') =>
    roles.forEach((k) => (palette ? el.style.setProperty(pre + k, palette[k]!) : el.style.removeProperty(pre + k)));
  const tile = (group: HTMLElement) => $<HTMLInputElement>('[value=custom]', group).parentElement!;
  const theme = (group: HTMLElement) => namedThemes.find((t) => t.id === $<HTMLInputElement>('.tts :checked', group).value);
  const groups = $$('.tg');
  const mode = (group: HTMLElement) => group.dataset.mode as Mode;

  const paint = () => {
    const m: Mode = lt.checked ? 'light' : 'dark';
    const own = choices.own[m];
    const picked = $<HTMLInputElement>(`#${prefix(m)}-custom`)?.checked;
    setVars(site, own && picked ? custom(m, own).palette : null);
    background();
    for (const g of groups) {
      const gm = mode(g), l = look(gm), o = $('.own', g);
      const derived = choices.own[gm] ? custom(gm, l) : null;
      for (const f of $$('.cf', o)) {
        const key = f.dataset.k as 'base' | 'accent';
        const input = $<HTMLInputElement>('input', f);
        if (document.activeElement !== input) input.value = l[key];
        for (const b of $$('.sw0', f)) b.setAttribute('aria-pressed', String(b.dataset.hex === l[key]));
      }
      for (const r of $$<HTMLInputElement>('.rd input', o)) r.checked = +r.value === l.tint;
      $<HTMLSelectElement>('select', o).value = l.shade;
      o.classList.toggle('stored', !!choices.own[gm]);
      $('.mnote', o).textContent = derived?.accentMoved ? `Made ${derived.accentMoved} so it stands out.` : '';
      if (derived) {
        setVars($('.prev', o), derived.palette);
        setVars(tile(g), derived.palette, '--t-');
      } else {
        setVars($('.prev', o), derivePalette(l.base, gm, 'balanced'));
        tile(g).setAttribute('style', tile(g).dataset.was!);
      }
      const t = theme(g);
      const frame = !!t && t.palette.frame !== t.palette.frameEnd;
      $('.cnote', g).textContent = frame && t.highContrast ? 'Your copy comes without the colored frame, the outlines and the stronger text.'
        : frame ? 'Your copy comes without the colored frame.'
        : t?.highContrast ? 'Your copy comes without the outlines and the stronger text.' : '';
    }
  };

  for (const g of groups) {
    const m = mode(g), o = $('.own', g);
    const put = (patch: Partial<Look>) => { choices.own[m] = { ...look(m), ...patch }; save(); paint(); };
    tile(g).dataset.was = tile(g).getAttribute('style')!;
    for (const r of $$('.tts input', g)) {
      r.addEventListener('click', () => {
        if (!$('.pickc').classList.contains('match') && lt.checked !== (m === 'light')) $(`[name=mode][value=${m}]`).click();
        paint();
      });
    }
    for (const f of $$('.cf', o)) {
      const key = f.dataset.k as 'base' | 'accent';
      const input = $<HTMLInputElement>('input', f);
      input.addEventListener('input', () => {
        const v = input.value.trim().toLowerCase();
        if (/^#[0-9a-f]{6}$/.test(v)) put({ [key]: v });
      });
      for (const b of $$('.sw0', f)) b.addEventListener('click', () => put({ [key]: b.dataset.hex! }));
    }
    for (const r of $$<HTMLInputElement>('.rd input', o)) r.addEventListener('change', () => put({ tint: +r.value }));
    $<HTMLSelectElement>('select', o).addEventListener('change', (e) => put({ shade: (e.target as HTMLSelectElement).value }));
    $('.reset', o).addEventListener('click', () => { delete choices.own[m]; save(); paint(); });
    $('.start button', g).addEventListener('click', () => {
      const t = theme(g);
      if (!t) return;
      choices.own[m] = { base: t.base, accent: t.accent, tint: Math.round(t.tint * 100), shade: t.shade };
      choices[prefix(m)] = 'custom';
      $<HTMLInputElement>(`#${prefix(m)}-custom`).checked = true;
      save();
      paint();
    });
  }
  site.addEventListener('change', (e) => {
    const t = e.target as HTMLInputElement;
    if (['td', 'tl', 'lt', 'mode'].includes(t.name || t.id)) paint();
  });
  // theme.css decides what shows until a custom look is stored
  paint();
}
