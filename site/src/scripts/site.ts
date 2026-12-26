// The one script of every page. All text and links work without it.
import { appearance } from './appearance';
import { call } from './call';
import { clips } from './clip';
import { $, $$, site } from './dom';
import { say } from './say';
import { shares } from './shares';
import { background, choices, lightSwitch, save } from './store';
import { trimmer } from './trimmer';

site.classList.add('js');

// the look follows you from page to page
const query = new URLSearchParams(location.search);
for (const k of ['td', 'tl', 'light'] as const) if (query.has(k)) Object.assign(choices, { [k]: query.get(k) });
for (const k of ['td', 'tl'] as const) {
  const chosen = document.getElementById(`${k}-${choices[k]}`) as HTMLInputElement | null;
  if (chosen) chosen.checked = true;
}
lightSwitch().checked = Number(choices.light) === 1;
background();
site.addEventListener('change', (e) => {
  const t = e.target as HTMLInputElement;
  if (t.name === 'td' || t.name === 'tl') choices[t.name] = t.value;
  else if (t.id === 'lt') choices.light = t.checked ? 1 : 0;
  else return;
  background();
  save();
});

for (const p of $$('.pk')) if (!$('.seg :checked', p)) $$<HTMLInputElement>('.seg input', p)[+p.className.match(/\bd(\d)/)![1]! - 1]!.checked = true;
for (const k of ['td', 'tl']) if (!$(`[name=${k}]:checked`)) (document.getElementById(`${k}-custom`) as HTMLInputElement).checked = true;

call();
shares();
clips();
for (const b of $$('.copy')) {
  b.addEventListener('click', async () => {
    const code = $('code', b.parentElement!), label = $('span', b);
    try { await navigator.clipboard.writeText(code.textContent!); label.textContent = 'Copied'; }
    catch { getSelection()!.selectAllChildren(code); label.textContent = 'Selected'; }
    setTimeout(() => { label.textContent = 'Copy'; }, 1600);
  });
}
trimmer();
appearance();

// a thread closes on Escape, as in the app
site.addEventListener('keydown', (e) => {
  if (e.key !== 'Escape') return;
  const thread = (e.target as Element).closest<HTMLFormElement>('.th');
  if (thread) { thread.reset(); $('input', thread).focus(); }
});

const more = $<HTMLDetailsElement>('.more');
if (more) {
  document.addEventListener('click', (e) => {
    const t = e.target as Element;
    if (!more.contains(t) || t.closest('.sheet a')) more.open = false;
  });
  more.addEventListener('keydown', (e) => { if (e.key === 'Escape') { more.open = false; $('summary', more).focus(); } });
}

// which download is yours
const agent = navigator.userAgent;
const os = /Android/.test(agent) ? 'android' : /iPhone|iPad|Mac/.test(agent) ? 'apple' : /Windows/.test(agent) ? 'windows' : /Linux/.test(agent) ? 'appimage' : '';
if (os) $$(`[data-os=${os}]`).forEach((r) => r.classList.add('mine'));
const get = $<HTMLAnchorElement>('.getone');
if (get) {
  const name = ({ windows: 'Windows', appimage: 'Linux', android: 'Android' } as Record<string, string>)[os];
  if (name) { get.href = get.dataset[os]!; $('span', get).textContent = `Download for ${name}`; }
  else if (os === 'apple') { get.href += '#web'; $('span', get).textContent = 'Use it in your browser'; }
}
say();
