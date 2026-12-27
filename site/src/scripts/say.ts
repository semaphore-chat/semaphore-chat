// The welcome page's composer answers back. Nothing leaves the page.
import { $, $$ } from './dom';

const REPLIES = ['hi! this is only a web page, so nobody else sees that', 'for the real thing you need a server. I can wait', 'ok now you’re just enjoying the text box'];

export function say() {
  const form = $<HTMLFormElement>('.say');
  if (!form) return;
  const log = $('.log.live');
  let said = 0;
  const add = (who: string, avatar: Element, text: string) => {
    const message = document.createElement('article');
    message.className = 'm';
    const body = document.createElement('div'), head = document.createElement('p'), name = document.createElement('b'), line = document.createElement('p');
    head.className = 'who';
    name.textContent = who;
    head.append(name);
    line.textContent = text;
    body.append(head, line);
    message.append(avatar, body);
    log.append(message);
  };
  form.addEventListener('submit', (e) => {
    e.preventDefault();
    const input = $<HTMLInputElement>('input', form);
    const text = input.value.trim();
    if (!text) return;
    input.value = '';
    const you = $('.you').cloneNode(true) as HTMLElement;
    you.style.cssText = 'width:42px;height:42px;font-size:14px';
    add('you', you, text);
    const samira = $$('.log .m').find((m) => $('.who b', m).textContent === 'Samira')!;
    const reply = REPLIES[Math.min(said++, 2)]!;
    setTimeout(() => add('Samira', samira.firstElementChild!.cloneNode(true) as Element, reply), 900);
  });
}
