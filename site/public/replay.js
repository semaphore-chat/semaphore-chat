// Puts the trim dialog in place of its still as the page is read, so nothing jumps when the page's
// script runs. A file of its own: the Content-Security-Policy allows no inline script.
{
  const box = document.currentScript.previousElementSibling;
  box.attachShadow({ mode: 'open' }).append(box.querySelector('template').content.cloneNode(true));
}
